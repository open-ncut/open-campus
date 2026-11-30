use crate::{
    auth::optional_viewer_did,
    config::Config,
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderValue, Uri, header::AUTHORIZATION},
    middleware::Next,
    response::Response,
};
use ring::digest::{SHA256, digest};
use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};
use tower_http::cors::{Any, CorsLayer};

fn http_url(raw: &str) -> Option<Uri> {
    let uri: Uri = raw.parse().ok()?;
    let authority = uri.authority()?;
    if !matches!(uri.scheme_str(), Some("http" | "https")) || authority.as_str().contains('@') {
        return None;
    }
    let host = authority.host();
    let suffix = authority.as_str().strip_prefix(host)?;
    if host.is_empty() || (!suffix.is_empty() && suffix.strip_prefix(':')?.parse::<u16>().is_err())
    {
        return None;
    }
    Some(uri)
}

pub(crate) fn is_loopback_url(raw: &str) -> bool {
    http_url(raw)
        .and_then(|u| u.host().map(str::to_ascii_lowercase))
        .is_some_and(|h| {
            h == "localhost"
                || h.trim_matches(['[', ']'])
                    .parse::<IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        })
}

fn origin(raw: &str, allow_path: bool) -> Option<HeaderValue> {
    let uri = http_url(raw)?;
    if !allow_path && (uri.path() != "/" || uri.query().is_some()) {
        return None;
    }
    let scheme = uri.scheme_str()?;
    let host = uri.host()?.to_ascii_lowercase();
    let port = uri.port_u16();
    let value = match (scheme, port) {
        ("http", Some(80)) | ("https", Some(443)) | (_, None) => format!("{scheme}://{host}"),
        (_, Some(port)) => format!("{scheme}://{host}:{port}"),
    };
    value.parse().ok()
}

pub fn build_cors_layer(cfg: &Config) -> CorsLayer {
    let layer = CorsLayer::new().allow_methods(Any).allow_headers(Any);
    if !cfg.allowed_origins.is_empty() {
        layer.allow_origin(
            cfg.allowed_origins
                .iter()
                .filter_map(|s| origin(s, false))
                .collect::<Vec<_>>(),
        )
    } else if cfg.local_development() {
        layer.allow_origin(Any)
    } else {
        layer.allow_origin(
            origin(&cfg.public_url, true)
                .into_iter()
                .collect::<Vec<_>>(),
        )
    }
}

// Compare fixed-size digests, including when the supplied token has the wrong length.
#[allow(deprecated)]
pub(crate) fn valid_token(expected: &str, supplied: &str) -> bool {
    ring::constant_time::verify_slices_are_equal(
        digest(&SHA256, expected.as_bytes()).as_ref(),
        digest(&SHA256, supplied.as_bytes()).as_ref(),
    )
    .is_ok()
}

pub(crate) async fn authorize_admin(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> XrpcResult<Response> {
    if let Some(expected) = state
        .config
        .admin_token
        .as_deref()
        .filter(|s| !s.trim().is_empty())
    {
        let authorized = req
            .headers()
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split_once(' '))
            .is_some_and(|(scheme, token)| {
                scheme.eq_ignore_ascii_case("Bearer") && valid_token(expected, token)
            });
        if !authorized {
            return Err(XrpcError::unauthorized("Admin bearer token required"));
        }
    } else if !req.uri().path().starts_with("/admin/sync/") {
        return Err(XrpcError::service_unavailable(
            "Admin moderation is unconfigured",
        ));
    }
    Ok(next.run(req).await)
}

const MAX_BUCKETS: usize = 4096;

struct Window {
    started: Instant,
    counts: HashMap<String, u32>,
}

pub struct RateLimiter {
    limit: u32,
    window: Mutex<Window>,
}

impl RateLimiter {
    pub fn new(limit: u32) -> Self {
        Self {
            limit,
            window: Mutex::new(Window {
                started: Instant::now(),
                counts: HashMap::new(),
            }),
        }
    }

    fn admit(&self, key: String) -> bool {
        let mut window = self.window.lock().unwrap_or_else(|e| e.into_inner());
        if window.started.elapsed() >= Duration::from_secs(60) {
            window.counts.clear();
            window.started = Instant::now();
        }
        if window.counts.len() >= MAX_BUCKETS && !window.counts.contains_key(&key) {
            return false;
        }
        let count = window.counts.entry(key).or_default();
        if *count >= self.limit {
            return false;
        }
        *count += 1;
        true
    }
}

fn client_ip(req: &Request) -> Option<IpAddr> {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip());
    // The closed deployment's loopback nginx appends the actual client on the right.
    if peer.is_none_or(|ip| ip.is_loopback())
        && let Some(ip) = req
            .headers()
            .get_all("x-forwarded-for")
            .iter()
            .next_back()
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next()?.trim().parse().ok())
    {
        return Some(ip);
    }
    peer
}

pub(crate) async fn limit_write(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> XrpcResult<Response> {
    if state.rate_limiter.limit > 0 {
        let key = optional_viewer_did(req.headers(), &state.config.jwt_secret)
            .unwrap_or_else(|| client_ip(&req).map_or_else(|| "local".into(), |ip| ip.to_string()));
        if !state.rate_limiter.admit(key) {
            return Err(XrpcError::too_many_requests());
        }
    }
    Ok(next.run(req).await)
}
