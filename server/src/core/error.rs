use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde_json::json;
use std::borrow::Cow;

/// Errors at the application boundary. Persistence and domain code should not
/// know about XRPC; this type is mapped to the ATProto error envelope exactly
/// once, in `IntoResponse`.
#[derive(Debug)]
pub struct AppError {
    pub status: StatusCode,
    pub error: Cow<'static, str>,
    pub message: String,
}

impl AppError {
    pub fn new(
        status: StatusCode,
        error: impl Into<Cow<'static, str>>,
        msg: impl Into<String>,
    ) -> Self {
        Self {
            status,
            error: error.into(),
            message: msg.into(),
        }
    }

    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::bad_request_with_code("InvalidRequest", msg)
    }

    pub fn bad_request_with_code(
        error: impl Into<Cow<'static, str>>,
        msg: impl Into<String>,
    ) -> Self {
        Self::new(StatusCode::BAD_REQUEST, error, msg)
    }

    pub fn conflict_with_code(error: impl Into<Cow<'static, str>>, msg: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, error, msg)
    }

    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "AuthenticationRequired", msg)
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, "NotFound", msg)
    }

    pub fn too_many_requests() -> Self {
        Self::too_many_requests_with_message("Write limit reached. Retry in a minute.")
    }

    pub fn too_many_requests_with_message(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "RateLimitExceeded", msg)
    }

    pub fn service_unavailable(msg: impl Into<String>) -> Self {
        Self::new(StatusCode::SERVICE_UNAVAILABLE, "ServiceUnavailable", msg)
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "InternalServerError",
            msg,
        )
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(error: rusqlite::Error) -> Self {
        tracing::error!(%error, "database operation failed");
        Self::internal("Database operation failed")
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({
                "error": self.error,
                "message": self.message,
            })),
        )
            .into_response()
    }
}

pub type AppResult<T> = Result<T, AppError>;
