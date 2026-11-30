use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode, header},
};
use open_campus_server::{
    auth::issue_tokens, config::Config, db::Db, state::AppState, xrpc::build_router,
};
use serde_json::{Value, json};
use std::{path::PathBuf, process::Command, time::Duration};
use tower::ServiceExt;
use uuid::Uuid;

const ALICE: &str = "did:web:alice.test";
const BOB: &str = "did:web:bob.test";

struct Campus {
    app: Router,
    path: PathBuf,
    alice: String,
    bob: String,
}

impl Campus {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("campus-video-{}", Uuid::new_v4()));
        std::fs::create_dir(&path).unwrap();
        let mut config = Config::from_env();
        config.public_url = "http://127.0.0.1:3000".into();
        config.service_did = "did:web:campus.local".into();
        config.blob_dir = path.join("blobs");
        config.rate_limit_per_min = 1000;
        let alice = issue_tokens(ALICE, &config.jwt_secret).unwrap().0;
        let bob = issue_tokens(BOB, &config.jwt_secret).unwrap().0;
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            for (did, handle) in [(ALICE, "alice.campus.local"), (BOB, "bob.campus.local")] {
                conn.execute(
                    "INSERT INTO users (did, handle, created_at) VALUES (?1, ?2, ?3)",
                    [did, handle, "2026-01-01T00:00:00Z"],
                )
                .unwrap();
            }
        });
        let app = build_router(AppState::new(config, db));
        Self {
            app,
            path,
            alice,
            bob,
        }
    }

    async fn request(&self, request: Request<Body>, expected: StatusCode) -> (HeaderMap, Vec<u8>) {
        let response = self.app.clone().oneshot(request).await.unwrap();
        let (info, body) = response.into_parts();
        let bytes = to_bytes(body, 10 * 1024 * 1024).await.unwrap().to_vec();
        assert_eq!(info.status, expected, "{}", String::from_utf8_lossy(&bytes));
        (info.headers, bytes)
    }

    async fn json(
        &self,
        endpoint: &str,
        token: &str,
        body: Option<Value>,
        expected: StatusCode,
    ) -> Value {
        let request = Request::builder()
            .method(if body.is_some() {
                Method::POST
            } else {
                Method::GET
            })
            .uri(format!("/xrpc/{endpoint}"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(body.map_or_else(Body::empty, |value| Body::from(value.to_string())))
            .unwrap();
        let (_, bytes) = self.request(request, expected).await;
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn token(&self, token: &str, scope: &str) -> String {
        let query =
            format!("com.atproto.server.getServiceAuth?aud=did:web:campus.local&lxm={scope}");
        self.json(&query, token, None, StatusCode::OK).await["token"]
            .as_str()
            .unwrap()
            .into()
    }

    async fn upload(
        &self,
        token: &str,
        endpoint: &str,
        mime: &str,
        bytes: &[u8],
        expected: StatusCode,
    ) -> Value {
        let request = Request::post(format!("/xrpc/{endpoint}"))
            .header(header::AUTHORIZATION, format!("Bearer {token}"))
            .header(header::CONTENT_TYPE, mime)
            .body(Body::from(bytes.to_vec()))
            .unwrap();
        let (_, bytes) = self.request(request, expected).await;
        serde_json::from_slice(&bytes).unwrap()
    }
}

impl Drop for Campus {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

#[tokio::test]
async fn video_scope_and_caption_validation() {
    let campus = Campus::new();
    let limit = campus
        .token(&campus.alice, "app.bsky.video.getUploadLimits")
        .await;
    campus.json(
        "com.atproto.server.getServiceAuth?aud=did:web:unrelated.test&lxm=com.atproto.repo.uploadBlob",
        &campus.alice, None, StatusCode::BAD_REQUEST,
    ).await;
    campus
        .json(
            "app.bsky.video.getJobStatus?jobId=missing",
            &limit,
            None,
            StatusCode::UNAUTHORIZED,
        )
        .await;
    campus
        .upload(
            &campus.alice,
            "com.atproto.repo.uploadBlob",
            "text/vtt",
            b"<html>invalid</html>",
            StatusCode::BAD_REQUEST,
        )
        .await;
    let caption = campus
        .upload(
            &campus.alice,
            "com.atproto.repo.uploadBlob",
            "text/vtt",
            b"WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nA fixture\n",
            StatusCode::OK,
        )
        .await;
    assert_eq!(caption["blob"]["mimeType"], "text/vtt");
}

#[tokio::test]
#[ignore = "requires FFmpeg with libx264 and ffprobe"]
async fn multipart_video_publishes_and_serves_ranges() {
    let campus = Campus::new();
    let tool = std::env::var_os("OPEN_CAMPUS_FFMPEG").unwrap_or("/usr/bin/ffmpeg".into());
    let fixture = campus.path.join("source.mp4");
    let status = Command::new(tool)
        .args([
            "-v",
            "error",
            "-nostdin",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=160x90:rate=15",
            "-t",
            "1",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&fixture)
        .status()
        .unwrap();
    assert!(status.success());
    let mut bytes = std::fs::read(fixture).unwrap();
    // Pad a valid MP4 with a free-space box to cross a part boundary.
    let padding = 5 * 1024 * 1024_u32;
    bytes.extend_from_slice(&padding.to_be_bytes());
    bytes.extend_from_slice(b"free");
    bytes.resize(bytes.len() + padding as usize - 8, 0);

    let token = campus
        .token(&campus.alice, "com.atproto.repo.uploadBlob")
        .await;
    let input = json!({"name":"fixture.mp4","mimeType":"video/mp4","sizeBytes":bytes.len()});
    let plan = campus
        .json(
            "app.bsky.video.startUpload",
            &token,
            Some(input.clone()),
            StatusCode::OK,
        )
        .await;
    assert_eq!(
        plan,
        campus
            .json(
                "app.bsky.video.startUpload",
                &token,
                Some(input),
                StatusCode::OK
            )
            .await
    );
    assert_eq!(plan["partCount"], 2);
    let id = plan["jobId"].as_str().unwrap();
    let job = json!({"jobId": id});
    let status_endpoint = format!("app.bsky.video.getJobStatus?jobId={id}");
    campus
        .json(&status_endpoint, &campus.bob, None, StatusCode::NOT_FOUND)
        .await;
    let absent = campus
        .json(
            "app.bsky.video.finishUpload",
            &token,
            Some(job.clone()),
            StatusCode::BAD_REQUEST,
        )
        .await;
    assert_eq!(absent["error"], "MissingParts");

    let split = plan["partSizeBytes"].as_u64().unwrap() as usize;
    let second = format!("app.bsky.video.uploadPart?jobId={id}&partNumber=2");
    let first = format!("app.bsky.video.uploadPart?jobId={id}&partNumber=1");
    for _ in 0..2 {
        campus
            .upload(
                &token,
                &second,
                "application/octet-stream",
                &bytes[split..],
                StatusCode::OK,
            )
            .await;
    }
    bytes[split] = 1;
    campus
        .upload(
            &token,
            &second,
            "application/octet-stream",
            &bytes[split..],
            StatusCode::BAD_REQUEST,
        )
        .await;
    campus
        .upload(
            &token,
            &first,
            "application/octet-stream",
            &bytes[..split],
            StatusCode::OK,
        )
        .await;
    campus
        .json(
            "app.bsky.video.finishUpload",
            &token,
            Some(job),
            StatusCode::OK,
        )
        .await;

    let completed = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let response = campus
                .json(&status_endpoint, &campus.alice, None, StatusCode::OK)
                .await;
            let status = &response["jobStatus"];
            match status["state"].as_str() {
                Some("JOB_STATE_COMPLETED") => break status.clone(),
                Some("JOB_STATE_FAILED") => panic!("{status}"),
                _ => tokio::time::sleep(Duration::from_millis(125)).await,
            }
        }
    })
    .await
    .expect("transcode deadline elapsed");
    assert_eq!(completed["progress"], 100);
    let created = campus.json(
        "com.atproto.repo.createRecord", &campus.alice,
        Some(json!({
            "repo": ALICE, "collection":"app.bsky.feed.post",
            "record": {
                "$type":"app.bsky.feed.post", "text":"Video fixture",
                "createdAt":"2026-01-01T00:00:00Z",
                "embed":{"$type":"app.bsky.embed.video","video":completed["blob"],"alt":"A test pattern"}
            }
        })), StatusCode::OK,
    ).await;
    let uri = created["uri"].as_str().unwrap();
    let posts = campus
        .json(
            &format!("app.bsky.feed.getPosts?uris={}", urlencoding::encode(uri)),
            &campus.alice,
            None,
            StatusCode::OK,
        )
        .await;
    let video = &posts["posts"][0]["embed"];
    assert_eq!(video["$type"], "app.bsky.embed.video#view");
    assert_eq!(video["alt"], "A test pattern");
    assert_eq!(video["aspectRatio"], json!({"width":160,"height":90}));
    let path = video["playlist"]
        .as_str()
        .unwrap()
        .strip_prefix("http://127.0.0.1:3000")
        .unwrap();
    let range = Request::get(path)
        .header(header::RANGE, "bytes=0-63")
        .body(Body::empty())
        .unwrap();
    let (headers, body) = campus.request(range, StatusCode::PARTIAL_CONTENT).await;
    assert_eq!(headers[header::CONTENT_TYPE], "video/mp4");
    assert_eq!(
        headers[header::CONTENT_RANGE],
        format!("bytes 0-63/{}", completed["blob"]["size"])
    );
    assert_eq!(body.len(), 64);
    assert_eq!(&body[4..8], b"ftyp");
    let head = Request::head(path).body(Body::empty()).unwrap();
    let (headers, body) = campus.request(head, StatusCode::OK).await;
    assert_eq!(
        headers[header::CONTENT_LENGTH],
        completed["blob"]["size"].to_string()
    );
    assert!(body.is_empty());
}
