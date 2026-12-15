use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use axum::http::{HeaderMap, header};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use tokio::sync::Semaphore;

const ALLOWED_WIDTHS: &[u32] = &[96, 240, 360, 640, 960];
const WEBP_QUALITY: f32 = 76.0;
const JPEG_QUALITY: u8 = 78;
const MAX_CONCURRENT_TRANSFORMS: usize = 4;

fn transform_semaphore() -> &'static Semaphore {
    static SEM: OnceLock<Semaphore> = OnceLock::new();
    SEM.get_or_init(|| Semaphore::new(MAX_CONCURRENT_TRANSFORMS))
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

pub(crate) fn accepts_webp(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|accept| accept.to_ascii_lowercase().contains("image/webp"))
}

pub(crate) fn is_transformable_mime(mime: &str) -> bool {
    matches!(
        mime.split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
            .as_str(),
        "image/jpeg" | "image/png" | "image/webp"
    )
}

pub(crate) async fn resolve_blob_variant(
    blob_dir: &Path,
    cid: &str,
    orig_path: &Path,
    orig_mime: &str,
    requested_w: u32,
    want_webp: bool,
) -> Option<(PathBuf, &'static str)> {
    let bucket = snap_width(requested_w)?;
    if !is_transformable_mime(orig_mime) {
        return None;
    }

    let (ext, target_mime) = if want_webp {
        ("webp", "image/webp")
    } else {
        ("jpg", "image/jpeg")
    };

    let thumb_dir = blob_dir.join("_thumbs");
    let thumb_path = thumb_dir.join(format!("{cid}_w{bucket}.{ext}"));

    if tokio::fs::metadata(&thumb_path)
        .await
        .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    {
        return Some((thumb_path, target_mime));
    }

    let _permit = transform_semaphore().acquire().await.ok()?;

    if tokio::fs::metadata(&thumb_path)
        .await
        .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    {
        return Some((thumb_path, target_mime));
    }

    let orig_owned = orig_path.to_path_buf();
    let thumb_dir_owned = thumb_dir.clone();
    let thumb_path_owned = thumb_path.clone();
    let cid_owned = cid.to_string();

    let generated = tokio::task::spawn_blocking(move || {
        generate_variant(
            &orig_owned,
            &thumb_dir_owned,
            &thumb_path_owned,
            &cid_owned,
            bucket,
            want_webp,
        )
    })
    .await
    .ok()
    .and_then(Result::ok);

    generated.map(|()| (thumb_path, target_mime))
}

fn generate_variant(
    orig_path: &Path,
    thumb_dir: &Path,
    thumb_path: &Path,
    cid: &str,
    bucket: u32,
    want_webp: bool,
) -> Result<(), String> {
    let reader = image::ImageReader::open(orig_path)
        .map_err(|e| format!("open image: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("guess format: {e}"))?;
    let mut img = reader.decode().map_err(|e| format!("decode image: {e}"))?;

    if img.width() > bucket && img.width() > 0 {
        let new_h = ((u64::from(img.height()) * u64::from(bucket) + u64::from(img.width()) / 2)
            / u64::from(img.width()))
        .max(1) as u32;
        img = img.resize_exact(bucket, new_h, FilterType::Triangle);
    }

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

    std::fs::create_dir_all(thumb_dir).map_err(|e| format!("create thumb dir: {e}"))?;
    let tmp_path = thumb_dir.join(format!(".tmp_{cid}_{}", uuid::Uuid::new_v4()));
    std::fs::write(&tmp_path, &encoded).map_err(|e| format!("write tmp thumb: {e}"))?;
    if let Err(e) = std::fs::rename(&tmp_path, thumb_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("rename thumb: {e}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use image::{DynamicImage, Rgb, RgbImage};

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
    fn accept_header_detects_webp() {
        let mut headers = HeaderMap::new();
        assert!(!accepts_webp(&headers));

        headers.insert(
            header::ACCEPT,
            HeaderValue::from_static("image/avif,image/webp,image/apng,*/*;q=0.8"),
        );
        assert!(accepts_webp(&headers));

        headers.insert(
            header::ACCEPT,
            HeaderValue::from_static("image/png,image/jpeg,*/*;q=0.8"),
        );
        assert!(!accepts_webp(&headers));
    }

    #[tokio::test]
    async fn generates_and_caches_webp_and_jpeg_variants() {
        let tmp = std::env::temp_dir().join(format!("oc-thumb-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).expect("mkdir");
        let orig = tmp.join("orig.png");
        let img = DynamicImage::ImageRgb8(RgbImage::from_pixel(800, 400, Rgb([40, 120, 220])));
        img.save(&orig).expect("save png");

        let cid = "bafkreihdwdcefgh4dqkjv67uzcmw7ojee6xedzdetojuzjevtenxquvyku";
        let (webp_path, webp_mime) = resolve_blob_variant(&tmp, cid, &orig, "image/png", 360, true)
            .await
            .expect("webp variant");
        assert_eq!(webp_mime, "image/webp");
        assert!(webp_path.exists());
        let decoded_webp = image::open(&webp_path).expect("decode webp");
        assert_eq!(decoded_webp.width(), 360);
        assert_eq!(decoded_webp.height(), 180);

        let (jpg_path, jpg_mime) = resolve_blob_variant(&tmp, cid, &orig, "image/png", 360, false)
            .await
            .expect("jpeg variant");
        assert_eq!(jpg_mime, "image/jpeg");
        assert!(jpg_path.exists());
        let decoded_jpg = image::open(&jpg_path).expect("decode jpeg");
        assert_eq!(decoded_jpg.width(), 360);
        assert_eq!(decoded_jpg.height(), 180);

        // GIF should not be transformed
        assert!(
            resolve_blob_variant(&tmp, cid, &orig, "image/gif", 360, true)
                .await
                .is_none()
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
