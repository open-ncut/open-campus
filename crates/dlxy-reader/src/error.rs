use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("failed to build HTTP client: {0}")]
    HttpClientBuild(#[source] reqwest::Error),

    #[error("invalid HTTP header value for `{name}`: {source}")]
    InvalidHeader {
        name: &'static str,
        #[source]
        source: reqwest::header::InvalidHeaderValue,
    },

    #[error("request to {endpoint} failed: {source}")]
    Request {
        endpoint: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("{endpoint} returned HTTP status {status}")]
    HttpStatus { endpoint: String, status: u16 },

    #[error("failed to decode {endpoint} JSON: {source}")]
    DecodeJson {
        endpoint: String,
        #[source]
        source: reqwest::Error,
    },

    #[error("{endpoint} returned API error code={code} msg={msg}")]
    Api {
        endpoint: String,
        code: i64,
        msg: String,
    },

    #[error("{endpoint} returned code=1 without data")]
    MissingData { endpoint: String },

    #[error("failed to decrypt post{}: {reason}", post_id.map_or_else(String::new, |id| format!(" id={id}")))]
    Decrypt {
        post_id: Option<u64>,
        reason: String,
    },

    #[error("decrypted content is empty for post id={post_id}")]
    EmptyContent { post_id: u64 },

    #[error("invalid timestamp {timestamp} for {kind} id={id}")]
    InvalidTimestamp {
        kind: &'static str,
        id: u64,
        timestamp: i64,
    },
}

impl Error {
    /// Returns `true` if the error is transient and safe to retry (timeout, connect failure, 429, or 5xx).
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Request { source, .. } => source.is_timeout() || source.is_connect(),
            Self::HttpStatus { status, .. } => *status == 429 || (500..600).contains(status),
            _ => false,
        }
    }
}
