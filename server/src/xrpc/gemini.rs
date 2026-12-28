//! Shared Gemini structured generation and HTTP transport for the translation relay.
use super::server::TempFile;
use crate::config::TranslateConfig;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

const UPSTREAM_TIMEOUT_SECS: u64 = 15;
const UPSTREAM_MAX_ATTEMPTS: usize = 3;
const UPSTREAM_RETRY_DELAY_MS: [u64; 2] = [250, 750];
const MAX_ERROR_BODY_CHARS: usize = 300;

fn body_snippet(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let trimmed = text.trim();
    let mut chars = trimmed.chars();
    let snippet: String = chars.by_ref().take(MAX_ERROR_BODY_CHARS).collect();
    if chars.next().is_some() {
        format!("{snippet}…")
    } else {
        snippet
    }
}

#[derive(Debug, Deserialize)]
struct GeminiGenerateResponse {
    #[serde(default)]
    candidates: Vec<GeminiCandidate>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GeminiCandidate {
    content: Option<GeminiContent>,
    finish_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GeminiContent {
    #[serde(default)]
    parts: Vec<GeminiPart>,
}

#[derive(Debug, Deserialize)]
struct GeminiPart {
    #[serde(default)]
    thought: bool,
    text: Option<String>,
}

async fn post_once(curl: &Path, url: &str, headers: &str, body: &[u8]) -> Result<Vec<u8>, String> {
    let path = std::env::temp_dir().join(format!(
        "open-campus-upstream-{}.json",
        uuid::Uuid::new_v4()
    ));
    {
        use std::io::Write;
        let mut options = fs::OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&path)
            .map_err(|error| format!("open upstream payload failed: {error}"))?;
        if let Err(error) = file.write_all(body) {
            let _ = fs::remove_file(&path);
            return Err(format!("write upstream payload failed: {error}"));
        }
    }
    let _guard = TempFile(path.clone());

    // --header @- reads LF-separated lines. curl adds CRLF on the wire.
    let mut child = Command::new(curl)
        .args([
            "--silent",
            "--show-error",
            "--fail-with-body",
            "--max-time",
            "10",
            "--request",
            "POST",
            url,
            "--header",
            "@-",
            "--data-binary",
        ])
        .arg(format!("@{}", path.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("spawn curl failed: {error}"))?;

    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "curl stdin is unavailable".to_string())?;
        stdin
            .write_all(headers.as_bytes())
            .await
            .map_err(|error| format!("write upstream headers failed: {error}"))?;
    }

    let output = timeout(
        Duration::from_secs(UPSTREAM_TIMEOUT_SECS),
        child.wait_with_output(),
    )
    .await
    .map_err(|_| "Upstream request timed out".to_string())?
    .map_err(|error| format!("wait for curl failed: {error}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let msg = format!(
            "Upstream request failed ({}): {} {}",
            output.status,
            stderr.trim(),
            body_snippet(&output.stdout)
        );
        return Err(msg.trim_end().to_string());
    }

    Ok(output.stdout)
}

fn is_retryable_upstream_error(error: &str) -> bool {
    const RETRYABLE_STATUSES: [&str; 5] = [
        "returned error: 429",
        "returned error: 500",
        "returned error: 502",
        "returned error: 503",
        "returned error: 504",
    ];
    const RETRYABLE_CURL_ERRORS: [&str; 5] = [
        "curl: (7)",
        "curl: (18)",
        "curl: (28)",
        "curl: (52)",
        "curl: (56)",
    ];
    error.starts_with("Upstream request timed out")
        || RETRYABLE_STATUSES
            .iter()
            .any(|needle| error.contains(needle))
        || RETRYABLE_CURL_ERRORS
            .iter()
            .any(|needle| error.contains(needle))
}

pub(super) async fn post_json_via_curl(
    curl: &Path,
    url: &str,
    headers: &str,
    body: Vec<u8>,
) -> Result<Vec<u8>, String> {
    for attempt in 0..UPSTREAM_MAX_ATTEMPTS {
        match post_once(curl, url, headers, &body).await {
            Ok(response) => return Ok(response),
            Err(error)
                if attempt + 1 < UPSTREAM_MAX_ATTEMPTS && is_retryable_upstream_error(&error) =>
            {
                tracing::warn!(
                    attempt = attempt + 1,
                    %error,
                    "Upstream request failed transiently; retrying"
                );
                let delay_ms = UPSTREAM_RETRY_DELAY_MS.get(attempt).copied().unwrap_or(0);
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
            Err(error) => return Err(error),
        }
    }
    Err("Upstream request failed".to_string())
}

pub(super) async fn generate<T: DeserializeOwned>(
    cfg: &TranslateConfig,
    instruction: &str,
    input: Value,
    schema: Value,
) -> Result<T, String> {
    let api_key = cfg
        .gemini_key()
        .ok_or_else(|| "Gemini API key is not configured".to_string())?;
    let request_body = json!({
        "systemInstruction": {
            "parts": [{ "text": instruction }]
        },
        "contents": [{
            "role": "user",
            "parts": [{ "text": input.to_string() }]
        }],
        "safetySettings": [
            { "category": "HARM_CATEGORY_HARASSMENT", "threshold": "BLOCK_ONLY_HIGH" },
            { "category": "HARM_CATEGORY_HATE_SPEECH", "threshold": "BLOCK_ONLY_HIGH" },
            { "category": "HARM_CATEGORY_SEXUALLY_EXPLICIT", "threshold": "BLOCK_ONLY_HIGH" },
            { "category": "HARM_CATEGORY_DANGEROUS_CONTENT", "threshold": "BLOCK_ONLY_HIGH" }
        ],
        "generationConfig": {
            "temperature": 0.1,
            "responseMimeType": "application/json",
            "responseSchema": schema
        }
    });
    let body = serde_json::to_vec(&request_body)
        .map_err(|error| format!("encode gemini payload failed: {error}"))?;
    let headers = format!("Content-Type: application/json\nx-goog-api-key: {api_key}\n");

    let stdout = post_json_via_curl(&cfg.curl, &cfg.url, &headers, body).await?;
    let response: GeminiGenerateResponse = serde_json::from_slice(&stdout)
        .map_err(|error| format!("decode gemini response failed: {error}"))?;
    let candidate = response
        .candidates
        .into_iter()
        .next()
        .ok_or_else(|| "Gemini response returned no candidates".to_string())?;
    if candidate
        .finish_reason
        .as_deref()
        .is_some_and(|reason| reason != "STOP")
    {
        return Err("Gemini did not finish normally".into());
    }
    let raw_json: String = candidate
        .content
        .map(|content| {
            content
                .parts
                .into_iter()
                .filter(|part| !part.thought)
                .filter_map(|part| part.text)
                .collect()
        })
        .unwrap_or_default();
    serde_json::from_str(&raw_json).map_err(|error| format!("decode Gemini JSON failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn body_snippet_handles_empty_multibyte_and_long_inputs() {
        assert_eq!(body_snippet(b""), "");
        assert_eq!(body_snippet(b"  \n\t  "), "");

        let short = "权限不足：API key 无效";
        assert_eq!(body_snippet(short.as_bytes()), short);

        let exact = "中".repeat(MAX_ERROR_BODY_CHARS);
        assert_eq!(body_snippet(exact.as_bytes()), exact);

        let long = "汉".repeat(MAX_ERROR_BODY_CHARS + 5);
        let truncated = body_snippet(long.as_bytes());
        assert_eq!(truncated.chars().count(), MAX_ERROR_BODY_CHARS + 1);
        assert!(truncated.ends_with('…'));
        assert_eq!(
            truncated.strip_suffix('…'),
            Some("汉".repeat(MAX_ERROR_BODY_CHARS).as_str())
        );
    }
}
