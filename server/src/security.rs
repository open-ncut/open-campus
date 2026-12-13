use crate::{
    auth::optional_viewer_did,
    config::Config,
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderValue, Uri, header, header::AUTHORIZATION},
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
///
/// Checks `Origin` first; if `Origin` is present, it must match and `Referer`
/// is not consulted as a fallback. Only when `Origin` is absent is `Referer`
/// checked. Fails closed when neither header is present or valid.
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

struct DayBucket {
    day: String,
    count: u32,
}

/// Process-local per-key daily counter. Restarting the process resets it, which
/// is acceptable for the single-instance closed deployment.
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

/// Resolve the caller IP assuming loopback proxies (`127.0.0.1/32`, `::1/128`).
pub(crate) fn client_ip_from_headers(headers: &HeaderMap, peer: Option<IpAddr>) -> Option<IpAddr> {
    client_ip_with_trusted(headers, peer, &default_trusted_proxies())
}

/// Stable, salted client IP hash used by share scans and legacy challenge limits.
pub(crate) fn hashed_client_ip(headers: &HeaderMap, peer: Option<IpAddr>, salt: &str) -> String {
    let raw_ip = client_ip_from_headers(headers, peer)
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

/// Outcome of the password-reset pre-checks.
pub(crate) enum PasswordResetLimit {
    Allowed,
    /// The target email has hit its daily cap. Callers should return the same
    /// success response as a normal request so the cap cannot be used to probe
    /// whether an address exists.
    Throttled,
    /// The caller IP has hit its per-minute cap.
    IpLimited,
}

/// Rate-limit unauthenticated password-reset requests by both caller IP and
/// target email. The caller IP bucket prevents spraying many addresses and the
/// email bucket prevents mailbox flooding. Both limits are checked before any
/// account lookup so the response does not reveal whether the address exists.
pub(crate) fn check_password_reset_limit(
    state: &AppState,
    headers: &HeaderMap,
    email: &str,
) -> PasswordResetLimit {
    let key = client_ip_with_trusted(headers, None, &state.config.trusted_proxies)
        .map_or_else(|| "local".to_string(), |ip| ip.to_string());
    if state.password_reset_limiter.limit > 0 && !state.password_reset_limiter.admit(key) {
        return PasswordResetLimit::IpLimited;
    }
    if !state.password_reset_daily_limiter.admit(email) {
        return PasswordResetLimit::Throttled;
    }
    PasswordResetLimit::Allowed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(xff: Option<&str>) -> HeaderMap {
        let mut headers = HeaderMap::new();
        if let Some(value) = xff {
            headers.insert("x-forwarded-for", HeaderValue::from_str(value).unwrap());
        }
        headers
    }

    #[test]
    fn hashed_client_ip_is_stable_and_salted() {
        let h = headers(Some("203.0.113.9"));
        let first = hashed_client_ip(&h, None, "secret-a");
        assert_eq!(first, hashed_client_ip(&h, None, "secret-a"));
        assert_ne!(first, hashed_client_ip(&h, None, "secret-b"));
    }

    #[test]
    fn hashed_client_ip_uses_the_rightmost_forwarded_entry() {
        let forwarded = headers(Some("198.51.100.1, 203.0.113.9"));
        let rightmost = headers(Some("203.0.113.9"));
        let leftmost = headers(Some("198.51.100.1"));
        assert_eq!(
            hashed_client_ip(&forwarded, None, "secret"),
            hashed_client_ip(&rightmost, None, "secret")
        );
        assert_ne!(
            hashed_client_ip(&forwarded, None, "secret"),
            hashed_client_ip(&leftmost, None, "secret")
        );
    }

    #[test]
    fn hashed_client_ip_prefers_a_non_loopback_peer() {
        let peer: IpAddr = "198.51.100.4".parse().unwrap();
        let with_forwarded = hashed_client_ip(&headers(Some("203.0.113.9")), Some(peer), "secret");
        let without_forwarded = hashed_client_ip(&headers(None), Some(peer), "secret");
        assert_eq!(with_forwarded, without_forwarded);
    }

    #[test]
    fn daily_limiter_counts_per_key_and_day() {
        let limiter = DailyLimiter::new(2);
        assert!(limiter.admit_at("alice", "2026-12-05"));
        assert!(limiter.admit_at("alice", "2026-12-05"));
        assert!(!limiter.admit_at("alice", "2026-12-05"));
        assert!(limiter.admit_at("bob", "2026-12-05"));
        assert!(limiter.admit_at("alice", "2026-12-06"));

        let unlimited = DailyLimiter::new(0);
        for _ in 0..10 {
            assert!(unlimited.admit_at("alice", "2026-12-05"));
        }
    }

    fn cors_test_config(
        public_url: &str,
        is_production: bool,
        allowed_origins: Vec<&str>,
    ) -> Config {
        let mut cfg = Config::from_env();
        cfg.public_url = public_url.to_string();
        cfg.is_production = is_production;
        cfg.allowed_origins = allowed_origins.into_iter().map(str::to_owned).collect();
        cfg
    }

    fn cors_test_router(cfg: &Config) -> axum::Router {
        axum::Router::new()
            .route(
                "/xrpc/com.atproto.server.createSession",
                axum::routing::post(|| async { "ok" }),
            )
            .layer(build_cors_layer(cfg))
    }

    #[tokio::test]
    async fn cors_local_dev_mirrors_origin_with_credentials() {
        use axum::body::Body;
        use axum::http::{Method, Request, StatusCode};
        use tower::ServiceExt;

        let cfg = cors_test_config("http://localhost:3000", false, vec![]);
        assert!(cfg.local_development());
        let app = cors_test_router(&cfg);

        let preflight = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri("/xrpc/com.atproto.server.createSession")
                    .header(header::ORIGIN, "http://localhost:8081")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .header(
                        header::ACCESS_CONTROL_REQUEST_HEADERS,
                        "authorization, content-type",
                    )
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(preflight.status(), StatusCode::OK);
        assert_eq!(
            preflight.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            Some(&HeaderValue::from_static("http://localhost:8081"))
        );
        assert_eq!(
            preflight
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS),
            Some(&HeaderValue::from_static("true"))
        );
        assert_eq!(
            preflight
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_METHODS),
            Some(&HeaderValue::from_static("POST"))
        );
        assert_eq!(
            preflight
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_HEADERS),
            Some(&HeaderValue::from_static("authorization, content-type"))
        );

        let post_resp = app
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri("/xrpc/com.atproto.server.createSession")
                    .header(header::ORIGIN, "http://localhost:8081")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(post_resp.status(), StatusCode::OK);
        assert_eq!(
            post_resp.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            Some(&HeaderValue::from_static("http://localhost:8081"))
        );
        assert_eq!(
            post_resp
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS),
            Some(&HeaderValue::from_static("true"))
        );
    }

    #[tokio::test]
    async fn cors_production_allows_only_public_origin_with_credentials() {
        use axum::body::Body;
        use axum::http::{Method, Request};
        use tower::ServiceExt;

        let cfg = cors_test_config("https://campus.example.edu/app", true, vec![]);
        assert!(!cfg.local_development());
        let app = cors_test_router(&cfg);

        let allowed = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri("/xrpc/com.atproto.server.createSession")
                    .header(header::ORIGIN, "https://campus.example.edu")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            allowed.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            Some(&HeaderValue::from_static("https://campus.example.edu"))
        );
        assert_eq!(
            allowed
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS),
            Some(&HeaderValue::from_static("true"))
        );

        let disallowed = app
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri("/xrpc/com.atproto.server.createSession")
                    .header(header::ORIGIN, "https://evil.example")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            disallowed
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            None
        );
    }

    #[tokio::test]
    async fn cors_explicit_allowed_origins_take_precedence() {
        use axum::body::Body;
        use axum::http::{Method, Request};
        use tower::ServiceExt;

        let cfg = cors_test_config(
            "http://localhost:3000",
            false,
            vec!["https://web.campus.example"],
        );
        let app = cors_test_router(&cfg);

        let allowed = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri("/xrpc/com.atproto.server.createSession")
                    .header(header::ORIGIN, "https://web.campus.example")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            allowed.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            Some(&HeaderValue::from_static("https://web.campus.example"))
        );
        assert_eq!(
            allowed
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_CREDENTIALS),
            Some(&HeaderValue::from_static("true"))
        );

        let disallowed = app
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri("/xrpc/com.atproto.server.createSession")
                    .header(header::ORIGIN, "http://localhost:8081")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            disallowed
                .headers()
                .get(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            None
        );
    }

    #[test]
    fn ip_cidr_parses_ipv4_ipv6_and_matches_bounds() {
        let v4 = IpCidr::parse("10.89.0.0/24").unwrap();
        assert!(v4.contains("10.89.0.50".parse().unwrap()));
        assert!(!v4.contains("10.89.1.50".parse().unwrap()));
        assert!(!v4.contains("::1".parse().unwrap()));

        let v4_zero = IpCidr::parse("0.0.0.0/0").unwrap();
        assert!(v4_zero.contains("203.0.113.9".parse().unwrap()));

        let v6 = IpCidr::parse("fd00:1234::/32").unwrap();
        assert!(v6.contains("fd00:1234::5".parse().unwrap()));
        assert!(!v6.contains("fd00:5678::5".parse().unwrap()));

        let host_v6 = IpCidr::parse("::1").unwrap();
        assert!(host_v6.contains("::1".parse().unwrap()));
        assert!(!host_v6.contains("::2".parse().unwrap()));

        assert!(IpCidr::parse("10.0.0.1/33").is_none());
        assert!(IpCidr::parse("::1/129").is_none());
        assert!(IpCidr::parse("").is_none());
    }

    #[test]
    fn client_ip_peels_trusted_proxies_from_right_to_left() {
        let trusted = vec![
            IpCidr::parse("127.0.0.1/32").unwrap(),
            IpCidr::parse("::1/128").unwrap(),
            IpCidr::parse("10.89.0.0/24").unwrap(),
        ];

        // Multi-hop Podman edge (10.89.0.50) behind Caddy (127.0.0.1) with spoofed leftmost IP.
        let edge_peer: IpAddr = "10.89.0.50".parse().unwrap();
        let h = headers(Some("198.51.100.77, 203.0.113.9, 127.0.0.1"));
        assert_eq!(
            client_ip_with_trusted(&h, Some(edge_peer), &trusted),
            Some("203.0.113.9".parse().unwrap())
        );

        // Multiple XFF headers preserve left-to-right hop order.
        let mut multi_xff = HeaderMap::new();
        multi_xff.append("x-forwarded-for", HeaderValue::from_static("198.51.100.1"));
        multi_xff.append(
            "x-forwarded-for",
            HeaderValue::from_static("203.0.113.10, 10.89.0.2"),
        );
        assert_eq!(
            client_ip_with_trusted(&multi_xff, Some(edge_peer), &trusted),
            Some("203.0.113.10".parse().unwrap())
        );

        // Untrusted peer cannot spoof XFF.
        let direct_peer: IpAddr = "198.51.100.4".parse().unwrap();
        assert_eq!(
            client_ip_with_trusted(&h, Some(direct_peer), &trusted),
            Some(direct_peer)
        );

        // Malformed XFF token stops peeling and falls back to peer.
        let malformed = headers(Some("bad-token, 127.0.0.1"));
        assert_eq!(
            client_ip_with_trusted(&malformed, Some(edge_peer), &trusted),
            Some(edge_peer)
        );

        // All entries trusted -> returns leftmost trusted IP.
        let all_trusted = headers(Some("10.89.0.10, 127.0.0.1"));
        assert_eq!(
            client_ip_with_trusted(&all_trusted, Some(edge_peer), &trusted),
            Some("10.89.0.10".parse().unwrap())
        );
    }

    #[test]
    fn verify_same_origin_checks_origin_and_referer_strictly() {
        let prod_cfg = cors_test_config("https://campus.example.edu", true, vec![]);

        let make_headers = |origin: Option<&str>, referer: Option<&str>, host: Option<&str>| {
            let mut h = HeaderMap::new();
            if let Some(o) = origin {
                h.insert(header::ORIGIN, HeaderValue::from_str(o).unwrap());
            }
            if let Some(r) = referer {
                h.insert(header::REFERER, HeaderValue::from_str(r).unwrap());
            }
            if let Some(host_val) = host {
                h.insert(header::HOST, HeaderValue::from_str(host_val).unwrap());
            }
            h
        };

        // Matches public_url origin.
        assert!(verify_same_origin(
            &make_headers(Some("https://campus.example.edu"), None, None),
            &prod_cfg
        ));
        assert!(verify_same_origin(
            &make_headers(Some("https://campus.example.edu:443"), None, None),
            &prod_cfg
        ));
        // Referer fallback when Origin is absent.
        assert!(verify_same_origin(
            &make_headers(
                None,
                Some("https://campus.example.edu/admin/ui/login"),
                None
            ),
            &prod_cfg
        ));
        // Rejects missing headers, null origin, wrong scheme/host, and mismatched Origin even with good Referer.
        assert!(!verify_same_origin(
            &make_headers(None, None, None),
            &prod_cfg
        ));
        assert!(!verify_same_origin(
            &make_headers(Some("null"), None, None),
            &prod_cfg
        ));
        assert!(!verify_same_origin(
            &make_headers(Some("http://campus.example.edu"), None, None),
            &prod_cfg
        ));
        assert!(!verify_same_origin(
            &make_headers(
                Some("https://evil.example"),
                Some("https://campus.example.edu/admin/ui/login"),
                None
            ),
            &prod_cfg
        ));
        // Production never trusts Host header override.
        assert!(!verify_same_origin(
            &make_headers(Some("http://127.0.0.1:3000"), None, Some("127.0.0.1:3000")),
            &prod_cfg
        ));

        // Local dev allows loopback Host match (e.g. 127.0.0.1:3000 when public_url is localhost:3000).
        let dev_cfg = cors_test_config("http://localhost:3000", false, vec![]);
        assert!(verify_same_origin(
            &make_headers(Some("http://127.0.0.1:3000"), None, Some("127.0.0.1:3000")),
            &dev_cfg
        ));
        assert!(!verify_same_origin(
            &make_headers(Some("http://evil.example"), None, Some("evil.example")),
            &dev_cfg
        ));

        // Production with OPEN_CAMPUS_ADMIN_ORIGIN accepts that exact loopback origin,
        // rejects other origins/ports, and never trusts a non-loopback admin_origin.
        let mut tunnel_cfg = cors_test_config("https://campus.example.edu", true, vec![]);
        tunnel_cfg.admin_origin = Some("http://localhost:8443".to_string());
        assert!(verify_same_origin(
            &make_headers(Some("http://localhost:8443"), None, None),
            &tunnel_cfg
        ));
        assert!(verify_same_origin(
            &make_headers(None, Some("http://localhost:8443/admin/ui/login"), None),
            &tunnel_cfg
        ));
        assert!(!verify_same_origin(
            &make_headers(Some("http://localhost:9999"), None, None),
            &tunnel_cfg
        ));
        assert!(!verify_same_origin(
            &make_headers(Some("https://evil.example"), None, None),
            &tunnel_cfg
        ));

        let mut bad_admin_origin_cfg = cors_test_config("https://campus.example.edu", true, vec![]);
        bad_admin_origin_cfg.admin_origin = Some("https://evil.example".to_string());
        assert!(!verify_same_origin(
            &make_headers(Some("https://evil.example"), None, None),
            &bad_admin_origin_cfg
        ));
    }
}
