#[cfg(test)]
mod tests;

use crate::{
    auth::optional_viewer_did,
    config::Config,
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    extract::{ConnectInfo, FromRequestParts, Request, State},
    http::{HeaderMap, HeaderValue, Uri, header, header::AUTHORIZATION, request::Parts},
    middleware::Next,
    response::{IntoResponse, Response},
};
use chrono::Utc;
use ring::digest::{SHA256, digest};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};
use tower_http::cors::{AllowHeaders, AllowMethods, AllowOrigin, CorsLayer};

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

pub(crate) fn canonical_origin(raw: &str, allow_path: bool) -> Option<String> {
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
    Some(value)
}

fn origin(raw: &str, allow_path: bool) -> Option<HeaderValue> {
    canonical_origin(raw, allow_path)?.parse().ok()
}

/// Verify that a browser state-changing request originates from this site.
pub(crate) fn verify_same_origin(headers: &HeaderMap, config: &Config) -> bool {
    let Some(expected_public) = canonical_origin(&config.public_url, true) else {
        return false;
    };
    let supplied = if let Some(origin_val) = headers.get(header::ORIGIN) {
        let Ok(raw) = origin_val.to_str() else {
            return false;
        };
        let Some(parsed) = canonical_origin(raw.trim(), false) else {
            return false;
        };
        parsed
    } else if let Some(referer_val) = headers.get(header::REFERER) {
        let Ok(raw) = referer_val.to_str() else {
            return false;
        };
        let Some(parsed) = canonical_origin(raw.trim(), true) else {
            return false;
        };
        parsed
    } else {
        return false;
    };

    if supplied == expected_public {
        return true;
    }

    if let Some(ref raw_admin_origin) = config.admin_origin
        && is_loopback_url(raw_admin_origin)
        && canonical_origin(raw_admin_origin, false).as_deref() == Some(supplied.as_str())
    {
        return true;
    }

    if config.local_development()
        && let Some(host) = headers.get(header::HOST).and_then(|v| v.to_str().ok())
    {
        let host_url = format!("http://{}", host.trim());
        if is_loopback_url(&host_url)
            && canonical_origin(&host_url, false).as_deref() == Some(supplied.as_str())
        {
            return true;
        }
    }

    false
}

pub fn build_cors_layer(cfg: &Config) -> CorsLayer {
    let layer = CorsLayer::new()
        .allow_credentials(true)
        .allow_methods(AllowMethods::mirror_request())
        .allow_headers(AllowHeaders::mirror_request());
    if !cfg.allowed_origins.is_empty() {
        layer.allow_origin(
            cfg.allowed_origins
                .iter()
                .filter_map(|s| origin(s, false))
                .collect::<Vec<_>>(),
        )
    } else if cfg.local_development() {
        layer.allow_origin(AllowOrigin::mirror_request())
    } else {
        layer.allow_origin(
            origin(&cfg.public_url, true)
                .into_iter()
                .collect::<Vec<_>>(),
        )
    }
}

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

struct DayBucket {
    day: String,
    count: u32,
}

/// Process-local per-key daily counter.
pub struct DailyLimiter {
    limit: u32,
    buckets: Mutex<HashMap<String, DayBucket>>,
}

impl DailyLimiter {
    pub fn new(limit: u32) -> Self {
        Self {
            limit,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn admit(&self, key: &str) -> bool {
        let day = Utc::now().format("%Y-%m-%d").to_string();
        self.admit_at(key, &day)
    }

    pub fn admit_at(&self, key: &str, day: &str) -> bool {
        if self.limit == 0 {
            return true;
        }

        let mut buckets = self.buckets.lock().unwrap_or_else(|e| e.into_inner());
        if !buckets.contains_key(key) && buckets.len() >= MAX_BUCKETS {
            buckets.retain(|_, bucket| bucket.day == day);
        }
        let bucket = buckets.entry(key.to_owned()).or_insert_with(|| DayBucket {
            day: day.to_owned(),
            count: 0,
        });
        if bucket.day != day {
            bucket.day = day.to_owned();
            bucket.count = 0;
        }
        if bucket.count >= self.limit {
            return false;
        }
        bucket.count += 1;
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpCidr {
    V4 { net: u32, prefix: u8 },
    V6 { net: u128, prefix: u8 },
}

impl IpCidr {
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        match trimmed.split_once('/') {
            Some((addr_str, prefix_str)) => {
                let ip: IpAddr = addr_str.trim().parse().ok()?;
                let prefix: u8 = prefix_str.trim().parse().ok()?;
                match ip {
                    IpAddr::V4(v4) if prefix <= 32 => {
                        let mask = v4_mask(prefix);
                        Some(Self::V4 {
                            net: u32::from(v4) & mask,
                            prefix,
                        })
                    }
                    IpAddr::V6(v6) if prefix <= 128 => {
                        let mask = v6_mask(prefix);
                        Some(Self::V6 {
                            net: u128::from(v6) & mask,
                            prefix,
                        })
                    }
                    _ => None,
                }
            }
            None => match trimmed.parse::<IpAddr>().ok()? {
                IpAddr::V4(v4) => Some(Self::V4 {
                    net: u32::from(v4),
                    prefix: 32,
                }),
                IpAddr::V6(v6) => Some(Self::V6 {
                    net: u128::from(v6),
                    prefix: 128,
                }),
            },
        }
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        match (*self, ip) {
            (Self::V4 { net, prefix }, IpAddr::V4(v4)) => (u32::from(v4) & v4_mask(prefix)) == net,
            (Self::V6 { net, prefix }, IpAddr::V6(v6)) => (u128::from(v6) & v6_mask(prefix)) == net,
            _ => false,
        }
    }
}

fn v4_mask(prefix: u8) -> u32 {
    if prefix == 0 {
        0
    } else {
        !0u32 << (32 - prefix)
    }
}

fn v6_mask(prefix: u8) -> u128 {
    if prefix == 0 {
        0
    } else {
        !0u128 << (128 - prefix)
    }
}

pub(crate) fn default_trusted_proxies() -> Vec<IpCidr> {
    vec![
        IpCidr::V4 {
            net: u32::from(Ipv4Addr::LOCALHOST),
            prefix: 32,
        },
        IpCidr::V6 {
            net: u128::from(Ipv6Addr::LOCALHOST),
            prefix: 128,
        },
    ]
}

/// Optional Axum extractor for the direct socket peer IP when `ConnectInfo<SocketAddr>` is present.
#[derive(Debug, Clone, Copy, Default)]
pub struct OptionalPeerIp(pub Option<IpAddr>);

impl<S: Send + Sync> FromRequestParts<S> for OptionalPeerIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(Self(
            parts
                .extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|info| info.0.ip()),
        ))
    }
}

fn client_ip(req: &Request, trusted: &[IpCidr]) -> Option<IpAddr> {
    let peer = req
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip());
    client_ip_with_trusted(req.headers(), peer, trusted)
}

/// Resolve the caller IP by peeling trusted reverse-proxy hops from right to left
/// in `X-Forwarded-For`, returning the first untrusted client IP.
pub(crate) fn client_ip_with_trusted(
    headers: &HeaderMap,
    peer: Option<IpAddr>,
    trusted: &[IpCidr],
) -> Option<IpAddr> {
    if let Some(peer_ip) = peer
        && !trusted.iter().any(|cidr| cidr.contains(peer_ip))
    {
        return Some(peer_ip);
    }

    let mut entries = Vec::new();
    for header_val in headers.get_all("x-forwarded-for") {
        let Ok(raw) = header_val.to_str() else {
            return peer;
        };
        for part in raw.split(',') {
            entries.push(part.trim());
        }
    }
    if entries.is_empty() {
        return peer;
    }

    let mut leftmost_trusted: Option<IpAddr> = None;
    for entry in entries.into_iter().rev() {
        let Ok(ip) = entry.parse::<IpAddr>() else {
            return peer;
        };
        if trusted.iter().any(|cidr| cidr.contains(ip)) {
            leftmost_trusted = Some(ip);
        } else {
            return Some(ip);
        }
    }
    leftmost_trusted.or(peer)
}

/// Stable, salted client IP hash honoring `trusted` reverse-proxy CIDRs.
pub(crate) fn hashed_client_ip(
    headers: &HeaderMap,
    peer: Option<IpAddr>,
    trusted: &[IpCidr],
    salt: &str,
) -> String {
    let raw_ip = client_ip_with_trusted(headers, peer, trusted)
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "local".to_string());
    let mut hasher = Sha256::new();
    hasher.update(salt.as_bytes());
    hasher.update(b":");
    hasher.update(raw_ip.as_bytes());
    hex::encode(&hasher.finalize()[..16])
}

pub(crate) async fn no_store_xrpc(req: Request, next: Next) -> Response {
    let is_xrpc = req.uri().path().starts_with("/xrpc/");
    let mut response = next.run(req).await;
    if is_xrpc && !has_strict_no_store(response.headers()) {
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

fn has_strict_no_store(headers: &HeaderMap) -> bool {
    let mut values = headers.get_all(header::CACHE_CONTROL).iter();
    let Some(first) = values.next() else {
        return false;
    };
    if values.next().is_some() {
        return false;
    }
    let Ok(raw) = first.to_str() else {
        return false;
    };
    let mut has_no_store = false;
    for directive in raw.split(',').map(str::trim) {
        if directive.eq_ignore_ascii_case("no-store") {
            has_no_store = true;
        } else {
            let lower = directive.to_ascii_lowercase();
            if lower == "public"
                || lower == "immutable"
                || lower.starts_with("max-age")
                || lower.starts_with("s-maxage")
            {
                return false;
            }
        }
    }
    has_no_store
}

pub(crate) async fn limit_write(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> XrpcResult<Response> {
    if state.rate_limiter.limit > 0 {
        let key =
            optional_viewer_did(req.headers(), &state.config.jwt_secret).unwrap_or_else(|| {
                client_ip(&req, &state.config.trusted_proxies)
                    .map_or_else(|| "local".into(), |ip| ip.to_string())
            });
        if !state.rate_limiter.admit(key) {
            return Err(XrpcError::too_many_requests());
        }
    }
    Ok(next.run(req).await)
}

fn check_ip_limiter(limiter: &RateLimiter, req: &Request, trusted: &[IpCidr]) -> Option<Response> {
    if limiter.limit > 0 {
        let key = client_ip(req, trusted).map_or_else(|| "local".into(), |ip| ip.to_string());
        if !limiter.admit(key) {
            let mut response = XrpcError::too_many_requests().into_response();
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
            return Some(response);
        }
    }
    None
}

pub(crate) async fn limit_auth_session(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if let Some(resp) = check_ip_limiter(
        &state.auth_session_limiter,
        &req,
        &state.config.trusted_proxies,
    ) {
        return resp;
    }
    next.run(req).await
}

pub(crate) async fn limit_invite_probe(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if let Some(resp) = check_ip_limiter(
        &state.invite_probe_limiter,
        &req,
        &state.config.trusted_proxies,
    ) {
        return resp;
    }
    next.run(req).await
}

pub(crate) enum PasswordResetLimit {
    Allowed,
    Throttled,
    IpLimited,
}

pub(crate) fn check_password_reset_limit(
    state: &AppState,
    headers: &HeaderMap,
    peer: Option<IpAddr>,
    email: &str,
) -> PasswordResetLimit {
    let key = client_ip_with_trusted(headers, peer, &state.config.trusted_proxies)
        .map_or_else(|| "local".to_string(), |ip| ip.to_string());
    if state.password_reset_limiter.limit > 0 && !state.password_reset_limiter.admit(key) {
        return PasswordResetLimit::IpLimited;
    }
    if !state.password_reset_daily_limiter.admit(email) {
        return PasswordResetLimit::Throttled;
    }
    PasswordResetLimit::Allowed
}
