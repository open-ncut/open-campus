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
    let trusted = default_trusted_proxies();
    let h = headers(Some("203.0.113.9"));
    let first = hashed_client_ip(&h, None, &trusted, "secret-a");
    assert_eq!(first, hashed_client_ip(&h, None, &trusted, "secret-a"));
    assert_ne!(first, hashed_client_ip(&h, None, &trusted, "secret-b"));
}

#[test]
fn hashed_client_ip_uses_the_rightmost_forwarded_entry_and_custom_trusted_proxies() {
    let trusted = default_trusted_proxies();
    let forwarded = headers(Some("198.51.100.1, 203.0.113.9"));
    let rightmost = headers(Some("203.0.113.9"));
    let leftmost = headers(Some("198.51.100.1"));
    assert_eq!(
        hashed_client_ip(&forwarded, None, &trusted, "secret"),
        hashed_client_ip(&rightmost, None, &trusted, "secret")
    );
    assert_ne!(
        hashed_client_ip(&forwarded, None, &trusted, "secret"),
        hashed_client_ip(&leftmost, None, &trusted, "secret")
    );

    let podman_trusted = vec![
        IpCidr::parse("127.0.0.1/32").unwrap(),
        IpCidr::parse("10.89.0.0/24").unwrap(),
    ];
    let edge_peer: IpAddr = "10.89.0.10".parse().unwrap();
    let podman_xff = headers(Some("198.51.100.77, 203.0.113.9, 127.0.0.1"));
    assert_eq!(
        hashed_client_ip(&podman_xff, Some(edge_peer), &podman_trusted, "secret"),
        hashed_client_ip(&rightmost, None, &trusted, "secret")
    );
}

#[test]
fn hashed_client_ip_prefers_a_non_trusted_peer() {
    let trusted = default_trusted_proxies();
    let peer: IpAddr = "198.51.100.4".parse().unwrap();
    let with_forwarded = hashed_client_ip(
        &headers(Some("203.0.113.9")),
        Some(peer),
        &trusted,
        "secret",
    );
    let without_forwarded = hashed_client_ip(&headers(None), Some(peer), &trusted, "secret");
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

fn cors_test_config(public_url: &str, is_production: bool, allowed_origins: Vec<&str>) -> Config {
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

    let edge_peer: IpAddr = "10.89.0.50".parse().unwrap();
    let h = headers(Some("198.51.100.77, 203.0.113.9, 127.0.0.1"));
    assert_eq!(
        client_ip_with_trusted(&h, Some(edge_peer), &trusted),
        Some("203.0.113.9".parse().unwrap())
    );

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

    let direct_peer: IpAddr = "198.51.100.4".parse().unwrap();
    assert_eq!(
        client_ip_with_trusted(&h, Some(direct_peer), &trusted),
        Some(direct_peer)
    );

    let malformed = headers(Some("bad-token, 127.0.0.1"));
    assert_eq!(
        client_ip_with_trusted(&malformed, Some(edge_peer), &trusted),
        Some(edge_peer)
    );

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

    assert!(verify_same_origin(
        &make_headers(Some("https://campus.example.edu"), None, None),
        &prod_cfg
    ));
    assert!(verify_same_origin(
        &make_headers(Some("https://campus.example.edu:443"), None, None),
        &prod_cfg
    ));
    assert!(verify_same_origin(
        &make_headers(
            None,
            Some("https://campus.example.edu/admin/ui/login"),
            None
        ),
        &prod_cfg
    ));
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
    assert!(!verify_same_origin(
        &make_headers(Some("http://127.0.0.1:3000"), None, Some("127.0.0.1:3000")),
        &prod_cfg
    ));

    let dev_cfg = cors_test_config("http://localhost:3000", false, vec![]);
    assert!(verify_same_origin(
        &make_headers(Some("http://127.0.0.1:3000"), None, Some("127.0.0.1:3000")),
        &dev_cfg
    ));
    assert!(!verify_same_origin(
        &make_headers(Some("http://evil.example"), None, Some("evil.example")),
        &dev_cfg
    ));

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
