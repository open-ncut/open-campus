use serde::Deserialize;

pub(super) const MAX_DIMENSION: u32 = 1920;
const MAX_REMUX_BITRATE_BPS: u64 = 5_000_000;
const MAX_REMUX_AUDIO_BITRATE_BPS: u64 = 256_000;
const MAX_REMUX_FPS: f64 = 61.0;

#[derive(Deserialize)]
pub(super) struct Probe {
    #[serde(default)]
    pub(super) streams: Vec<Stream>,
    pub(super) format: Option<Container>,
}

#[derive(Deserialize)]
pub(super) struct Stream {
    pub(super) codec_type: Option<String>,
    pub(super) codec_name: Option<String>,
    pub(super) codec_tag_string: Option<String>,
    pub(super) pix_fmt: Option<String>,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
    pub(super) sample_aspect_ratio: Option<String>,
    pub(super) avg_frame_rate: Option<String>,
    pub(super) r_frame_rate: Option<String>,
    pub(super) duration: Option<String>,
    pub(super) bit_rate: Option<String>,
    pub(super) channels: Option<u32>,
    #[serde(default)]
    pub(super) disposition: StreamDisposition,
    #[serde(default)]
    pub(super) side_data_list: Vec<SideData>,
    #[serde(default)]
    pub(super) tags: StreamTags,
}

#[derive(Default, Deserialize)]
pub(super) struct StreamDisposition {
    #[serde(default)]
    pub(super) attached_pic: u8,
}

#[derive(Deserialize)]
pub(super) struct SideData {
    pub(super) rotation: Option<f64>,
}

#[derive(Default, Deserialize)]
pub(super) struct StreamTags {
    pub(super) rotate: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct Container {
    pub(super) format_name: Option<String>,
    pub(super) duration: Option<String>,
    pub(super) bit_rate: Option<String>,
    pub(super) size: Option<String>,
}

impl Probe {
    pub(super) fn primary_video(&self) -> Option<&Stream> {
        self.streams.iter().find(|stream| {
            stream.codec_type.as_deref() == Some("video") && stream.disposition.attached_pic == 0
        })
    }

    pub(super) fn primary_audio(&self) -> Option<&Stream> {
        self.streams
            .iter()
            .find(|stream| stream.codec_type.as_deref() == Some("audio"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AudioMode {
    None,
    Copy,
    EncodeAac,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum VideoPlan {
    Remux { audio: AudioMode },
    Encode { needs_scale: bool },
}

pub(super) fn plan_video(
    probe: &Probe,
    video: &Stream,
    audio: Option<&Stream>,
    duration: f64,
) -> VideoPlan {
    if can_remux_video(probe, video, duration) {
        let audio_mode = match audio {
            None => AudioMode::None,
            Some(stream) if can_copy_audio(stream) => AudioMode::Copy,
            Some(_) => AudioMode::EncodeAac,
        };
        VideoPlan::Remux { audio: audio_mode }
    } else {
        VideoPlan::Encode {
            needs_scale: needs_scale_filter(video),
        }
    }
}

fn can_remux_video(probe: &Probe, video: &Stream, duration: f64) -> bool {
    let mp4_container = probe
        .format
        .as_ref()
        .and_then(|format| format.format_name.as_deref())
        .is_some_and(|names| names.split(',').any(|name| matches!(name, "mp4" | "mov")));
    if !mp4_container {
        return false;
    }
    if video.codec_name.as_deref() != Some("h264") {
        return false;
    }
    if let Some(tag) = video.codec_tag_string.as_deref()
        && tag != "avc1"
    {
        return false;
    }
    if video.pix_fmt.as_deref() != Some("yuv420p") {
        return false;
    }
    let (Some(width), Some(height)) = (video.width, video.height) else {
        return false;
    };
    if width == 0
        || height == 0
        || width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
    {
        return false;
    }
    if has_rotation(video) || !is_square_sar(video.sample_aspect_ratio.as_deref()) {
        return false;
    }
    let fps = video
        .avg_frame_rate
        .as_deref()
        .and_then(parse_frame_rate)
        .or_else(|| video.r_frame_rate.as_deref().and_then(parse_frame_rate));
    if !fps.is_some_and(|rate| rate <= MAX_REMUX_FPS) {
        return false;
    }
    let bitrate = effective_video_bitrate(probe, video, duration);
    bitrate.is_some_and(|bps| bps <= MAX_REMUX_BITRATE_BPS)
}

fn can_copy_audio(audio: &Stream) -> bool {
    if audio.codec_name.as_deref() != Some("aac") {
        return false;
    }
    if !matches!(audio.channels, Some(1 | 2)) {
        return false;
    }
    match audio.bit_rate.as_deref().and_then(parse_u64) {
        Some(bps) => bps <= MAX_REMUX_AUDIO_BITRATE_BPS,
        None => true,
    }
}

pub(super) fn needs_scale_filter(video: &Stream) -> bool {
    let (Some(width), Some(height)) = (video.width, video.height) else {
        return true;
    };
    width.max(height) > MAX_DIMENSION
        || !width.is_multiple_of(2)
        || !height.is_multiple_of(2)
        || !is_square_sar(video.sample_aspect_ratio.as_deref())
}

fn has_rotation(stream: &Stream) -> bool {
    let side_data_rotated = stream
        .side_data_list
        .iter()
        .filter_map(|item| item.rotation)
        .any(|angle| angle.is_finite() && (angle % 360.0).abs() > 0.01);
    let tag_rotated = stream
        .tags
        .rotate
        .as_deref()
        .and_then(|raw| raw.parse::<f64>().ok())
        .is_some_and(|angle| angle.is_finite() && (angle % 360.0).abs() > 0.01);
    side_data_rotated || tag_rotated
}

fn is_square_sar(raw: Option<&str>) -> bool {
    matches!(raw, None | Some("" | "1:1" | "0:1" | "N/A"))
}

fn parse_frame_rate(raw: &str) -> Option<f64> {
    let (num, den) = raw.split_once('/')?;
    let num = num.parse::<f64>().ok()?;
    let den = den.parse::<f64>().ok()?;
    if !num.is_finite() || !den.is_finite() || num <= 0.0 || den <= 0.0 {
        return None;
    }
    let rate = num / den;
    rate.is_finite().then_some(rate)
}

fn effective_video_bitrate(probe: &Probe, video: &Stream, duration: f64) -> Option<u64> {
    if let Some(bps) = video.bit_rate.as_deref().and_then(parse_u64) {
        return Some(bps);
    }
    if let Some(bps) = probe
        .format
        .as_ref()
        .and_then(|format| format.bit_rate.as_deref())
        .and_then(parse_u64)
    {
        return Some(bps);
    }
    let size = probe
        .format
        .as_ref()
        .and_then(|format| format.size.as_deref())
        .and_then(parse_u64)?;
    if !duration.is_finite() || duration <= 0.0 {
        return None;
    }
    let bps = (size as f64 * 8.0) / duration;
    (bps.is_finite() && bps > 0.0).then_some(bps as u64)
}

fn parse_u64(raw: &str) -> Option<u64> {
    raw.parse::<u64>().ok().filter(|&value| value > 0)
}

pub(super) fn parse_duration(raw: &str) -> Option<f64> {
    raw.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn probe_from(value: serde_json::Value) -> Probe {
        serde_json::from_value(value).expect("valid probe json")
    }

    fn compliant_mp4_probe() -> serde_json::Value {
        json!({
            "streams": [
                {
                    "codec_type": "video",
                    "codec_name": "h264",
                    "codec_tag_string": "avc1",
                    "pix_fmt": "yuv420p",
                    "width": 1080,
                    "height": 1920,
                    "sample_aspect_ratio": "1:1",
                    "avg_frame_rate": "60/1",
                    "r_frame_rate": "60/1",
                    "duration": "343.333333",
                    "bit_rate": "2621062",
                    "disposition": {"attached_pic": 0}
                },
                {
                    "codec_type": "audio",
                    "codec_name": "aac",
                    "channels": 1,
                    "bit_rate": "99707"
                }
            ],
            "format": {
                "format_name": "mov,mp4,m4a,3gp,3g2,mj2",
                "duration": "343.402667",
                "bit_rate": "2731986",
                "size": "117271450"
            }
        })
    }

    #[test]
    fn remux_plan_matches_compliant_1080p60_h264_aac() {
        let probe = probe_from(compliant_mp4_probe());
        let video = probe.primary_video().unwrap();
        let audio = probe.primary_audio();
        assert_eq!(
            plan_video(&probe, video, audio, 343.4),
            VideoPlan::Remux {
                audio: AudioMode::Copy
            }
        );
    }

    #[test]
    fn remux_plan_handles_silent_and_non_aac_audio() {
        let mut raw = compliant_mp4_probe();
        raw["streams"].as_array_mut().unwrap().truncate(1);
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Remux {
                audio: AudioMode::None
            }
        );

        let mut raw = compliant_mp4_probe();
        raw["streams"][1]["codec_name"] = json!("opus");
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Remux {
                audio: AudioMode::EncodeAac
            }
        );

        let mut raw = compliant_mp4_probe();
        raw["streams"][1]["channels"] = json!(6);
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Remux {
                audio: AudioMode::EncodeAac
            }
        );
    }

    #[test]
    fn non_compliant_inputs_fall_back_to_encode_with_appropriate_scale() {
        // HEVC 1080p: must encode, no scale needed.
        let mut raw = compliant_mp4_probe();
        raw["streams"][0]["codec_name"] = json!("hevc");
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Encode { needs_scale: false }
        );

        // 4K H.264: must encode and scale.
        let mut raw = compliant_mp4_probe();
        raw["streams"][0]["width"] = json!(3840);
        raw["streams"][0]["height"] = json!(2160);
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Encode { needs_scale: true }
        );

        // 10-bit pixel format: must encode for browser compatibility.
        let mut raw = compliant_mp4_probe();
        raw["streams"][0]["pix_fmt"] = json!("yuv420p10le");
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Encode { needs_scale: false }
        );

        // Rotated video (side_data_list): must encode to autorotate pixels.
        let mut raw = compliant_mp4_probe();
        raw["streams"][0]["side_data_list"] = json!([{"rotation": -90}]);
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Encode { needs_scale: false }
        );

        // High frame rate (120fps): must encode.
        let mut raw = compliant_mp4_probe();
        raw["streams"][0]["avg_frame_rate"] = json!("120/1");
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Encode { needs_scale: false }
        );

        // Excessive bitrate (12 Mbps): must encode.
        let mut raw = compliant_mp4_probe();
        raw["streams"][0]["bit_rate"] = json!("12000000");
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Encode { needs_scale: false }
        );

        // WebM container: must encode.
        let mut raw = compliant_mp4_probe();
        raw["format"]["format_name"] = json!("matroska,webm");
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Encode { needs_scale: false }
        );

        // Non-square SAR: must encode with scale/setsar.
        let mut raw = compliant_mp4_probe();
        raw["streams"][0]["sample_aspect_ratio"] = json!("4:3");
        let probe = probe_from(raw);
        assert_eq!(
            plan_video(
                &probe,
                probe.primary_video().unwrap(),
                probe.primary_audio(),
                10.0
            ),
            VideoPlan::Encode { needs_scale: true }
        );
    }

    #[test]
    fn primary_video_skips_attached_picture_streams() {
        let probe = probe_from(json!({
            "streams": [
                {
                    "codec_type": "video",
                    "codec_name": "mjpeg",
                    "width": 300,
                    "height": 300,
                    "disposition": {"attached_pic": 1}
                },
                {
                    "codec_type": "video",
                    "codec_name": "h264",
                    "width": 1280,
                    "height": 720,
                    "disposition": {"attached_pic": 0}
                }
            ]
        }));
        let video = probe.primary_video().unwrap();
        assert_eq!(video.codec_name.as_deref(), Some("h264"));
        assert_eq!(video.width, Some(1280));
    }
}
