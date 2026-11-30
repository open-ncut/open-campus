use crate::cid::encode_base32_lower;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicU8, Ordering},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
    time::timeout,
};

const MAX_DURATION_SECONDS: f64 = 600.0;
const MAX_PIXELS: u64 = 33_554_432;
const FORMAT_LIST: &str = "mov,mp4,m4a,3gp,3g2,mj2,matroska,webm,mpeg,gif";
const ENCODE_TIMEOUT: Duration = Duration::from_secs(20 * 60);
const PROBE_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) struct Tools {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

pub(super) struct Failure {
    pub code: &'static str,
    pub reason: &'static str,
}

impl Failure {
    pub(super) fn storage() -> Self {
        Self {
            code: "generic_failure",
            reason: "The video could not be stored",
        }
    }

    fn invalid(reason: &'static str) -> Self {
        Self {
            code: "validation_failure",
            reason,
        }
    }

    fn encoding() -> Self {
        Self {
            code: "encoding_failure",
            reason: "The video could not be encoded",
        }
    }
}

impl From<std::io::Error> for Failure {
    fn from(error: std::io::Error) -> Self {
        tracing::warn!(%error, "Video processing file operation failed");
        Self::storage()
    }
}

pub(super) struct Asset {
    pub path: PathBuf,
    pub cid: String,
    pub mime: &'static str,
    pub size: u64,
}

impl Asset {
    async fn read(path: PathBuf, mime: &'static str, max_bytes: u64) -> Result<Self, Failure> {
        let mut file = tokio::fs::File::open(&path).await?;
        let size = file.metadata().await?.len();
        if size == 0 || size > max_bytes {
            return Err(Failure::encoding());
        }
        let mut sha = Sha256::new();
        let mut block = vec![0; 64 * 1024];
        loop {
            let read = file.read(&mut block).await?;
            if read == 0 {
                break;
            }
            sha.update(&block[..read]);
        }
        file.sync_all().await?;
        let mut cid_bytes = vec![0x01, 0x55, 0x12, 0x20];
        cid_bytes.extend_from_slice(&sha.finalize());
        let cid = format!("b{}", encode_base32_lower(&cid_bytes));
        Ok(Self {
            path,
            cid,
            mime,
            size,
        })
    }
}

pub(super) struct Output {
    pub video: Asset,
    pub thumbnail: Asset,
    pub width: u32,
    pub height: u32,
}

#[derive(Deserialize)]
struct Probe {
    streams: Vec<VideoStream>,
    format: Option<Container>,
}

#[derive(Deserialize)]
struct VideoStream {
    width: u32,
    height: u32,
    duration: Option<String>,
}

#[derive(Deserialize)]
struct Container {
    duration: Option<String>,
}

impl Tools {
    pub(super) fn from_env() -> Option<Self> {
        let ffmpeg = executable("OPEN_CAMPUS_FFMPEG", "/usr/bin/ffmpeg")?;
        let ffprobe = executable("OPEN_CAMPUS_FFPROBE", "/usr/bin/ffprobe")?;
        Some(Self { ffmpeg, ffprobe })
    }

    pub(super) async fn transcode(
        &self,
        work: &Path,
        progress: &AtomicU8,
    ) -> Result<Output, Failure> {
        let input = work.join("input");
        let output = work.join("video.mp4");
        let thumbnail = work.join("poster.jpg");
        let source = self.probe(&input).await?;
        let source_stream = source
            .streams
            .first()
            .ok_or_else(|| Failure::invalid("no_video_stream"))?;
        if source_stream.width == 0
            || source_stream.height == 0
            || source_stream.width > 8192
            || source_stream.height > 8192
            || u64::from(source_stream.width) * u64::from(source_stream.height) > MAX_PIXELS
        {
            return Err(Failure::invalid("invalid_dimensions"));
        }
        let duration = source
            .format
            .as_ref()
            .and_then(|format| format.duration.as_deref())
            .and_then(parse_duration)
            .or_else(|| source_stream.duration.as_deref().and_then(parse_duration))
            .ok_or_else(|| Failure::invalid("invalid_duration"))?;
        if duration > MAX_DURATION_SECONDS {
            return Err(Failure::invalid("video_too_long"));
        }

        timeout(
            ENCODE_TIMEOUT,
            self.encode(&input, &output, duration, progress),
        )
        .await
        .map_err(|_| Failure::encoding())??;
        let converted = self.probe(&output).await.map_err(|_| Failure::encoding())?;
        let encoded = converted.streams.first().ok_or_else(Failure::encoding)?;
        if encoded.width == 0 || encoded.height == 0 || encoded.width.max(encoded.height) > 1920 {
            return Err(Failure::encoding());
        }

        let mut command = command(&self.ffmpeg);
        command
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-protocol_whitelist",
                "file,pipe",
                "-i",
            ])
            .arg(&output)
            .args([
                "-map",
                "0:V:0",
                "-frames:v",
                "1",
                "-vf",
                "scale=w='min(iw,640)':h='min(ih,640)':force_original_aspect_ratio=decrease",
                "-threads",
                "1",
                "-q:v",
                "4",
                "-update",
                "1",
            ])
            .arg(&thumbnail);
        if !timeout(PROBE_TIMEOUT, command.status())
            .await
            .map_err(|_| Failure::encoding())??
            .success()
        {
            return Err(Failure::encoding());
        }

        Ok(Output {
            video: Asset::read(output, "video/mp4", super::MAX_SIZE).await?,
            thumbnail: Asset::read(thumbnail, "image/jpeg", 5 * 1024 * 1024).await?,
            width: encoded.width,
            height: encoded.height,
        })
    }

    async fn probe(&self, input: &Path) -> Result<Probe, Failure> {
        let mut command = command(&self.ffprobe);
        command
            .args([
                "-v",
                "error",
                "-protocol_whitelist",
                "file,pipe",
                "-format_whitelist",
                FORMAT_LIST,
                "-select_streams",
                "V:0",
                "-show_entries",
                "stream=width,height,duration:format=duration",
                "-of",
                "json",
            ])
            .arg(input);
        let info = timeout(PROBE_TIMEOUT, command.output())
            .await
            .map_err(|_| Failure::invalid("invalid_video"))??;
        if !info.status.success() {
            return Err(Failure::invalid("invalid_video"));
        }
        serde_json::from_slice(&info.stdout).map_err(|_| Failure::invalid("invalid_video"))
    }

    async fn encode(
        &self,
        input: &Path,
        output: &Path,
        duration: f64,
        progress: &AtomicU8,
    ) -> Result<(), Failure> {
        let mut command = command(&self.ffmpeg);
        command.args([
            "-nostdin", "-v", "error", "-protocol_whitelist", "file,pipe",
            "-format_whitelist", FORMAT_LIST, "-max_alloc", "134217728",
            "-threads", "2", "-i",
        ]).arg(input).args([
            "-map", "0:V:0", "-map", "0:a:0?", "-map_metadata", "-1", "-map_chapters", "-1",
            "-vf", "scale=w='max(2,trunc(iw*min(1,1920/max(iw,ih))/2)*2)':h='max(2,trunc(ih*min(1,1920/max(iw,ih))/2)*2)',setsar=1",
            "-filter_threads", "2", "-threads", "2", "-c:v", "libx264", "-preset", "veryfast",
            "-pix_fmt", "yuv420p", "-crf", "23", "-maxrate", "3M", "-bufsize", "6M",
            "-r", "30", "-c:a", "aac", "-ac", "2", "-b:a", "128k",
            "-t", "600", "-movflags", "+faststart", "-progress", "pipe:1",
        ]).arg(output)
            .stdout(Stdio::piped());
        let mut child = command.spawn()?;
        let pipe = child.stdout.take().ok_or_else(Failure::encoding)?;
        let mut lines = BufReader::new(pipe).lines();
        while let Some(line) = lines.next_line().await? {
            if let Some(micros) = line
                .strip_prefix("out_time_us=")
                .or_else(|| line.strip_prefix("out_time_ms="))
                .and_then(|n| n.parse::<f64>().ok())
            {
                let percent = (micros / (duration * 1_000_000.0) * 100.0).clamp(0.0, 99.0) as u8;
                progress.fetch_max(percent, Ordering::Relaxed);
            }
        }
        if !child.wait().await?.success() {
            return Err(Failure::encoding());
        }
        Ok(())
    }
}

fn executable(variable: &str, fallback: &str) -> Option<PathBuf> {
    let path = std::env::var_os(variable).map_or_else(|| PathBuf::from(fallback), PathBuf::from);
    (path.is_absolute() && path.is_file()).then_some(path)
}

fn command(path: &Path) -> Command {
    let mut command = Command::new(path);
    command
        .kill_on_drop(true)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn parse_duration(raw: &str) -> Option<f64> {
    raw.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
}
