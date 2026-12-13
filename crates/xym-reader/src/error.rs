use thiserror::Error;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Error)]
pub enum Error {
    #[error("failed to build HTTP client: {0}")]
    HttpClientBuild(#[source] reqwest::Error),

    #[error("invalid HTTP header `{0}`")]
    InvalidHeader(String),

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
        source: serde_json::Error,
    },

    #[error("{endpoint} returned API code={code} msg={msg}")]
    Api {
        endpoint: String,
        status: Option<u16>,
        code: i64,
        msg: String,
    },

    #[error("{endpoint} returned a successful response without data")]
    MissingData { endpoint: String },

    #[error("invalid RFC3339 timestamp `{value}` for {kind} id={id}")]
    InvalidTimestamp {
        kind: &'static str,
        id: u64,
        value: String,
    },
}

impl Error {
    /// Returns `true` if the error is transient and safe to retry.
    ///
    /// Timeouts, connection failures, HTTP 429 and HTTP 5xx responses qualify.
    #[must_use]
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Request { source, .. } => source.is_timeout() || source.is_connect(),
            Self::HttpStatus { status, .. } => is_transient_status(*status),
            Self::Api { status, .. } => status.is_some_and(is_transient_status),
            Self::HttpClientBuild(_)
            | Self::InvalidHeader(_)
            | Self::DecodeJson { .. }
            | Self::MissingData { .. }
            | Self::InvalidTimestamp { .. } => false,
        }
    }
}

fn is_transient_status(status: u16) -> bool {
    status == 429 || (500..600).contains(&status)
}
