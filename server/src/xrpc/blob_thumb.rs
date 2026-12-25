use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, OnceLock};

use axum::http::{HeaderMap, header};
use image::codecs::avif::AvifEncoder;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ExtendedColorType, ImageEncoder, ImageFormat};
use tokio::sync::Semaphore;

const ALLOWED_WIDTHS: &[u32] = &[96, 240, 360, 640, 960];
const WEBP_QUALITY: f32 = 76.0;
const JPEG_QUALITY: u8 = 78;
const AVIF_QUALITY: u8 = 68;
const AVIF_SPEED: u8 = 6;
const MAX_CONCURRENT_TRANSFORMS: usize = 4;
const MAX_AVIF_IN_FLIGHT: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThumbAccept {
    pub avif: bool,
    pub webp: bool,
}

fn transform_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(MAX_CONCURRENT_TRANSFORMS))
}

fn avif_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(1))
}

fn avif_in_flight() -> &'static Mutex<HashSet<PathBuf>> {
    static SET: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    SET.get_or_init(|| Mutex::new(HashSet::new()))
}

struct AvifInFlightGuard(PathBuf);

impl Drop for AvifInFlightGuard {
    fn drop(&mut self) {
        if let Ok(mut set) = avif_in_flight().lock() {
            set.remove(&self.0);
        }
    }
}

pub(crate) fn snap_width(requested: u32) -> Option<u32> {
    if requested == 0 {
        return None;
    }
    Some(
        ALLOWED_WIDTHS
            .iter()
            .copied()
            .find(|&bucket| bucket >= requested)
            .unwrap_or(*ALLOWED_WIDTHS.last().expect("non-empty width buckets")),
    )
}

pub(crate) fn parse_thumb_accept(headers: &HeaderMap) -> ThumbAccept {
    let mut accept = ThumbAccept {
        avif: false,
        webp: false,
    };
    let Some(raw) = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()) else {
        return accept;
    };
    for part in raw.split(',') {
        let mut segments = part.split(';');
        let Some(media_type) = segments.next() else {
            continue;
        };
        let media = media_type.trim().to_ascii_lowercase();
        let rejected = segments.any(|param| {
            param.trim().split_once('=').is_some_and(|(k, v)| {
                k.trim().eq_ignore_ascii_case("q")
                    && v.trim().parse::<f32>().is_ok_and(|q| q <= 0.0)
            })
        });
        if rejected {
            continue;
        }
        match media.as_str() {
            "image/avif" => accept.avif = true,
            "image/webp" => accept.webp = true,
            _ => {}
        }
    }
    accept
}

fn base_mime(mime: &str) -> String {
    mime.split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase()
}

pub(crate) fn is_transformable_mime(mime: &str) -> bool {
    matches!(
        base_mime(mime).as_str(),
        "image/jpeg" | "image/png" | "image/webp" | "image/avif"
    )
}

async fn file_non_empty(path: &Path) -> bool {
    tokio::fs::metadata(path)
        .await
        .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
}

pub(crate) async fn resolve_blob_variant(
    blob_dir: &Path,
    cid: &str,
    orig_path: &Path,
    orig_mime: &str,
    requested_w: u32,
    accept: ThumbAccept,
) -> Option<(PathBuf, &'static str)> {
    let bucket = snap_width(requested_w)?;
    if !is_transformable_mime(orig_mime) {
        return None;
    }

    let thumb_dir = blob_dir.join("_thumbs");
    let avif_path = thumb_dir.join(format!("{cid}_w{bucket}.avif"));

    if accept.avif && file_non_empty(&avif_path).await {
        return Some((avif_path, "image/avif"));
    }

    let (ext, target_mime) = if accept.webp {
        ("webp", "image/webp")
    } else {
        ("jpg", "image/jpeg")
    };
    let imm_path = thumb_dir.join(format!("{cid}_w{bucket}.{ext}"));

    if !file_non_empty(&imm_path).await {
        let _permit = transform_semaphore().acquire().await.ok()?;
        if accept.avif && file_non_empty(&avif_path).await {
            return Some((avif_path, "image/avif"));
        }
        if !file_non_empty(&imm_path).await {
            let orig_owned = orig_path.to_path_buf();
            let mime_owned = orig_mime.to_string();
            let thumb_dir_owned = thumb_dir.clone();
            let imm_path_owned = imm_path.clone();
            let cid_owned = cid.to_string();
            let want_webp = accept.webp;

            tokio::task::spawn_blocking(move || {
                generate_sync_variant(
                    &orig_owned,
                    &mime_owned,
                    &thumb_dir_owned,
                    &imm_path_owned,
                    &cid_owned,
                    bucket,
                    want_webp,
                )
            })
            .await
            .ok()
            .and_then(Result::ok)?;
        }
    }

    if accept.avif {
        schedule_avif_bake(orig_path, orig_mime, &thumb_dir, &avif_path, cid, bucket);
    }

    Some((imm_path, target_mime))
}

fn schedule_avif_bake(
    orig_path: &Path,
    orig_mime: &str,
    thumb_dir: &Path,
    avif_path: &Path,
    cid: &str,
    bucket: u32,
) {
    {
        let Ok(mut set) = avif_in_flight().lock() else {
            return;
        };
        if set.contains(avif_path) || set.len() >= MAX_AVIF_IN_FLIGHT {
            return;
        }
        set.insert(avif_path.to_path_buf());
    }

    let orig_owned = orig_path.to_path_buf();
    let mime_owned = orig_mime.to_string();
    let thumb_dir_owned = thumb_dir.to_path_buf();
    let avif_path_owned = avif_path.to_path_buf();
    let cid_owned = cid.to_string();

    tokio::spawn(async move {
        let _guard = AvifInFlightGuard(avif_path_owned.clone());
        let Ok(_permit) = avif_semaphore().acquire().await else {
            return;
        };
        if file_non_empty(&avif_path_owned).await {
            return;
        }
        let result = tokio::task::spawn_blocking(move || {
            generate_avif_variant(
                &orig_owned,
                &mime_owned,
                &thumb_dir_owned,
                &avif_path_owned,
                &cid_owned,
                bucket,
            )
        })
        .await;
        if let Ok(Err(error)) = result {
            tracing::debug!(%error, "background AVIF thumbnail bake skipped");
        }
    });
}

fn decode_avif_with_bin(ffmpeg_bin: &Path, orig_path: &Path) -> Result<DynamicImage, String> {
    let output = Command::new(ffmpeg_bin)
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(orig_path)
        .args([
            "-frames:v",
            "1",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "pipe:1",
        ])
        .output()
        .map_err(|e| format!("spawn ffmpeg for avif: {e}"))?;
    if !output.status.success() || output.stdout.is_empty() {
        return Err(format!(
            "ffmpeg avif decode failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    image::load_from_memory_with_format(&output.stdout, ImageFormat::Png)
        .map_err(|e| format!("decode ffmpeg png output: {e}"))
}

fn decode_source_image(orig_path: &Path, orig_mime: &str) -> Result<DynamicImage, String> {
    if base_mime(orig_mime) == "image/avif" {
        let ffmpeg = std::env::var_os("OPEN_CAMPUS_FFMPEG")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/usr/bin/ffmpeg"));
        return decode_avif_with_bin(&ffmpeg, orig_path);
    }
    let reader = image::ImageReader::open(orig_path)
        .map_err(|e| format!("open image: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("guess format: {e}"))?;
    reader.decode().map_err(|e| format!("decode image: {e}"))
}

fn resize_for_bucket(img: DynamicImage, bucket: u32) -> DynamicImage {
    if img.width() > bucket && img.width() > 0 {
        let new_h = ((u64::from(img.height()) * u64::from(bucket) + u64::from(img.width()) / 2)
            / u64::from(img.width()))
        .max(1) as u32;
        img.resize_exact(bucket, new_h, FilterType::Triangle)
    } else {
        img
    }
}

fn write_atomic_thumb(
    thumb_dir: &Path,
    thumb_path: &Path,
    cid: &str,
    prefix: &str,
    encoded: &[u8],
) -> Result<(), String> {
    std::fs::create_dir_all(thumb_dir).map_err(|e| format!("create thumb dir: {e}"))?;
    let tmp_path = thumb_dir.join(format!(".tmp_{prefix}_{cid}_{}", uuid::Uuid::new_v4()));
    std::fs::write(&tmp_path, encoded).map_err(|e| format!("write tmp thumb: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp_path, thumb_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("rename thumb: {e}"));
    }
    Ok(())
}

fn generate_sync_variant(
    orig_path: &Path,
    orig_mime: &str,
    thumb_dir: &Path,
    thumb_path: &Path,
    cid: &str,
    bucket: u32,
    want_webp: bool,
) -> Result<(), String> {
    let img = resize_for_bucket(decode_source_image(orig_path, orig_mime)?, bucket);
    let encoded: Vec<u8> = if want_webp {
        if img.color().has_alpha() {
            let rgba = img.to_rgba8();
            let enc = webp::Encoder::from_rgba(&rgba, rgba.width(), rgba.height());
            enc.encode(WEBP_QUALITY).to_vec()
        } else {
            let rgb = img.to_rgb8();
            let enc = webp::Encoder::from_rgb(&rgb, rgb.width(), rgb.height());
            enc.encode(WEBP_QUALITY).to_vec()
        }
    } else {
        let rgb = img.to_rgb8();
        let mut out = Vec::new();
        let mut enc = JpegEncoder::new_with_quality(&mut out, JPEG_QUALITY);
        enc.encode_image(&rgb)
            .map_err(|e| format!("encode jpeg: {e}"))?;
        out
    };
    write_atomic_thumb(thumb_dir, thumb_path, cid, "sync", &encoded)
}

fn generate_avif_variant(
    orig_path: &Path,
    orig_mime: &str,
    thumb_dir: &Path,
    thumb_path: &Path,
    cid: &str,
    bucket: u32,
) -> Result<(), String> {
    let img = resize_for_bucket(decode_source_image(orig_path, orig_mime)?, bucket);
    let mut out = Vec::new();
    let enc = AvifEncoder::new_with_speed_quality(&mut out, AVIF_SPEED, AVIF_QUALITY)
        .with_num_threads(Some(1));
    if img.color().has_alpha() {
        let rgba = img.to_rgba8();
        enc.write_image(&rgba, rgba.width(), rgba.height(), ExtendedColorType::Rgba8)
            .map_err(|e| format!("encode avif rgba: {e}"))?;
    } else {
        let rgb = img.to_rgb8();
        enc.write_image(&rgb, rgb.width(), rgb.height(), ExtendedColorType::Rgb8)
            .map_err(|e| format!("encode avif rgb: {e}"))?;
    }
    write_atomic_thumb(thumb_dir, thumb_path, cid, "avif", &out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use image::{DynamicImage, Rgb, RgbImage};
    use std::time::Duration;

    #[test]
    fn width_buckets_snap_correctly() {
        assert_eq!(snap_width(0), None);
        assert_eq!(snap_width(1), Some(96));
        assert_eq!(snap_width(96), Some(96));
        assert_eq!(snap_width(97), Some(240));
        assert_eq!(snap_width(360), Some(360));
        assert_eq!(snap_width(500), Some(640));
        assert_eq!(snap_width(2000), Some(960));
    }

    #[test]
    fn accept_header_negotiates_avif_webp_and_q_zero() {
        let mut headers = HeaderMap::new();
        assert_eq!(
            parse_thumb_accept(&headers),
            ThumbAccept {
                avif: false,
                webp: false
            }
        );

        headers.insert(
            header::ACCEPT,
            HeaderValue::from_static("image/avif,image/webp,image/apng,*/*;q=0.8"),
        );
        assert_eq!(
            parse_thumb_accept(&headers),
            ThumbAccept {
                avif: true,
                webp: true
            }
        );

        headers.insert(
            header::ACCEPT,
            HeaderValue::from_static("image/avif;q=0, image/webp;q=0.9"),
        );
        assert_eq!(
            parse_thumb_accept(&headers),
            ThumbAccept {
                avif: false,
                webp: true
            }
        );

        headers.insert(
            header::ACCEPT,
            HeaderValue::from_static("image/png,image/jpeg,*/*;q=0.8"),
        );
        assert_eq!(
            parse_thumb_accept(&headers),
            ThumbAccept {
                avif: false,
                webp: false
            }
        );
    }

    #[tokio::test]
    async fn serves_webp_immediately_then_upgrades_to_baked_avif() {
        let tmp = std::env::temp_dir().join(format!("oc-thumb-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let orig = tmp.join("orig.png");
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(800, 400, Rgb([40, 120, 220])));
        img.save(&orig).expect("save png");

        let cid = "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku";
        let both = ThumbAccept {
            avif: true,
            webp: true,
        };
        let (first_path, first_mime) =
            resolve_blob_variant(&tmp, cid, &orig, "image/png", 360, both)
                .await
                .expect("immediate webp variant");
        assert_eq!(first_mime, "image/webp");
        let decoded_webp = image::open(&first_path).expect("decode webp");
        assert_eq!(decoded_webp.width(), 360);
        assert_eq!(decoded_webp.height(), 180);

        let avif_expected = tmp.join("_thumbs").join(format!("{cid}_w360.avif"));
        for _ in 0..250 {
            if file_non_empty(&avif_expected).await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            file_non_empty(&avif_expected).await,
            "background AVIF bake should complete"
        );

        let (second_path, second_mime) =
            resolve_blob_variant(&tmp, cid, &orig, "image/png", 360, both)
                .await
                .expect("cached avif variant");
        assert_eq!(second_mime, "image/avif");
        assert_eq!(second_path, avif_expected);
        let avif_bytes = std::fs::read(&second_path).expect("read avif");
        assert!(avif_bytes.len() >= 12 && &avif_bytes[4..12] == b"ftypavif");

        let (jpg_path, jpg_mime) = resolve_blob_variant(
            &tmp,
            cid,
            &orig,
            "image/png",
            360,
            ThumbAccept {
                avif: false,
                webp: false,
            },
        )
        .await
        .expect("jpeg variant");
        assert_eq!(jpg_mime, "image/jpeg");
        let decoded_jpg = image::open(&jpg_path).expect("decode jpeg");
        assert_eq!(decoded_jpg.width(), 360);
        assert_eq!(decoded_jpg.height(), 180);

        assert!(
            resolve_blob_variant(&tmp, cid, &orig, "image/gif", 360, both)
                .await
                .is_none()
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[cfg(unix)]
    #[test]
    fn decodes_avif_source_via_configured_ffmpeg_or_falls_back() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = std::env::temp_dir().join(format!("oc-avif-dec-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let sample_png = tmp.join("sample.png");
        DynamicImage::ImageRgb8(RgbImage::from_pixel(400, 200, Rgb([10, 20, 30])))
            .save(&sample_png)
            .expect("save png");

        let fake_ffmpeg = tmp.join("fake-ffmpeg.sh");
        std::fs::write(
            &fake_ffmpeg,
            format!("#!/bin/sh\ncat \"{}\"\n", sample_png.display()),
        )
        .expect("write script");
        std::fs::set_permissions(&fake_ffmpeg, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");

        let dummy_avif = tmp.join("input.avif");
        std::fs::write(&dummy_avif, b"dummy").expect("write dummy");

        let decoded = decode_avif_with_bin(&fake_ffmpeg, &dummy_avif).expect("decode via mock");
        assert_eq!(decoded.width(), 400);
        assert_eq!(decoded.height(), 200);

        let missing = tmp.join("nonexistent-ffmpeg");
        assert!(decode_avif_with_bin(&missing, &dummy_avif).is_err());

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
