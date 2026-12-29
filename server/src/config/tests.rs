use super::*;

#[test]
fn kek_contract_matches_campus_sync() {
    assert_eq!(
        hex::encode(derive_kek_from_secret("test-key-secret")),
        "4a57e42f211e1a0cea7f22b4c6a7bf2695bdad3943f74dfecbc823d6a4bca870"
    );
}

#[test]
fn local_asset_url_only_accepts_cids_and_own_blobs() {
    let cfg = Config::from_env();
    let cid = crate::cid::cid_from_bytes(b"asset-policy-test");
    assert_eq!(cfg.local_asset_url(&cid), Some(cfg.blob_url(&cid)));
    assert_eq!(
        cfg.local_asset_url(&format!("cid:{cid}")),
        Some(cfg.blob_url(&cid))
    );
    assert_eq!(
        cfg.local_asset_url(&format!("/blobs/{cid}")),
        Some(cfg.blob_url(&cid))
    );
    assert_eq!(
        cfg.local_asset_url(&format!("{}/blobs/{cid}", cfg.public_url)),
        Some(cfg.blob_url(&cid))
    );
    assert!(
        cfg.local_asset_url(&format!("https://evil.example/blobs/{cid}"))
            .is_none()
    );
    for external in [
        "https://img.xiaoyuancat.com/image/abc.jpg",
        "https://file.dolacc.com/avatar.jpg",
        "https://cdn.bsky.app/img/avatar/plain/did/x",
        "http://img.xiaoyuancat.com/image/abc.jpg",
        "https://evil.img.xiaoyuancat.com/image/abc.jpg",
        "https://img.xiaoyuancat.com:8443/image/abc.jpg",
        "https://user@img.xiaoyuancat.com/image/abc.jpg",
        "https://img.xiaoyuancat.com/image/abc.jpg?token=1",
        "https://img.xiaoyuancat.com/image/../secret.jpg",
        "http://localhost:3000/proxy/image?url=https%3A%2F%2Fevil.example%2Fx.jpg",
        "file:///etc/passwd",
    ] {
        assert!(
            cfg.local_asset_url(external).is_none(),
            "external asset must be rejected: {external}"
        );
    }
}

#[test]
fn default_school_ids_target_ncut() {
    assert_eq!(DEFAULT_DLXY_SCHOOL_ID, 12);
    assert_eq!(DEFAULT_XYM_SCHOOL_ID, 3);
    let cfg = Config::from_env();
    if std::env::var_os("OPEN_CAMPUS_DLXY_SCHOOL_ID").is_none() {
        assert_eq!(cfg.dlxy_school_id, DEFAULT_DLXY_SCHOOL_ID);
    }
    if std::env::var_os("OPEN_CAMPUS_XYM_SCHOOL_ID").is_none() {
        assert_eq!(cfg.xym_school_id, DEFAULT_XYM_SCHOOL_ID);
    }
    if std::env::var_os("OPEN_CAMPUS_SYSTEM_NOTICE_AUTHOR_DID").is_none() {
        assert_eq!(
            cfg.system_notice_author_did,
            DEFAULT_SYSTEM_NOTICE_AUTHOR_DID
        );
    }
}

#[test]
fn require_login_parsing_is_case_insensitive_and_safe() {
    assert_eq!(RequireLogin::default(), RequireLogin::Off);
    assert_eq!(RequireLogin::parse(""), RequireLogin::Off);
    assert_eq!(RequireLogin::parse("off"), RequireLogin::Off);
    assert_eq!(RequireLogin::parse("OFF"), RequireLogin::Off);
    assert_eq!(RequireLogin::parse("shadow"), RequireLogin::On);
    assert_eq!(RequireLogin::parse("Shadow"), RequireLogin::On);
    assert_eq!(RequireLogin::parse("on"), RequireLogin::On);
    assert_eq!(RequireLogin::parse("ON"), RequireLogin::On);
    assert_eq!(RequireLogin::parse("invalid-mode"), RequireLogin::Off);
    let cfg = Config::from_env();
    if std::env::var_os("OPEN_CAMPUS_REQUIRE_LOGIN").is_none() {
        assert_eq!(cfg.require_login, RequireLogin::Off);
    }
}

#[test]
fn invite_required_parsing_is_case_insensitive_and_defaults_false() {
    for truthy in ["on", "ON", " On ", "true", "TRUE", "True", "1", " 1 "] {
        assert!(
            parse_enabled_flag(truthy),
            "expected {truthy:?} to parse as enabled"
        );
    }
    for falsy in ["", " ", "off", "false", "0", "yes", "2", "invalid"] {
        assert!(
            !parse_enabled_flag(falsy),
            "expected {falsy:?} to parse as disabled"
        );
    }
    let cfg = Config::from_env();
    if std::env::var_os("OPEN_CAMPUS_INVITE_REQUIRED").is_none() {
        assert!(!cfg.invite_required);
    }
}

#[test]
fn discover_defaults_require_ranked_mode_and_configured_gemini_tags() {
    let cfg = Config::from_env();
    if std::env::var_os("OPEN_CAMPUS_DISCOVER_INCLUDE_SYNCED").is_none() {
        assert_eq!(
            cfg.discover_include_synced,
            cfg.discover_mode == DiscoverMode::Ranked
                && cfg.post_tags.is_some()
                && cfg
                    .translate
                    .as_ref()
                    .and_then(TranslateConfig::gemini_key)
                    .is_some()
        );
    }
}

#[test]
fn translate_config_redacts_token_and_defaults_none() {
    let cfg = Config::from_env();
    if std::env::var_os("OPEN_CAMPUS_TRANSLATE_URL").is_none()
        && std::env::var_os("OPEN_CAMPUS_TRANSLATE_PROVIDER").is_none()
    {
        assert!(cfg.translate.is_none());
    }
    let translate = TranslateConfig {
        provider: TranslateProvider::Relay,
        url: "http://127.0.0.1:8081/translate".into(),
        token: Some("super-secret-token".into()),
        curl: PathBuf::from("curl"),
    };
    let debug = format!("{translate:?}");
    assert!(!debug.contains("super-secret-token"), "{debug}");
    assert!(debug.contains("<redacted>"), "{debug}");
}

#[test]
fn translate_provider_infers_gemini_from_url_or_explicit_flag() {
    assert_eq!(
        TranslateProvider::from_env_and_url(
            None,
            "http://open-campus-edge:8081/gemini/v1beta/models/gemini-3.5-flash-lite:generateContent"
        ),
        TranslateProvider::Gemini
    );
    assert_eq!(
        TranslateProvider::from_env_and_url(None, "http://127.0.0.1:8081/translate"),
        TranslateProvider::Relay
    );
    assert_eq!(
        TranslateProvider::from_env_and_url(Some("gemini"), "http://127.0.0.1:8081/custom"),
        TranslateProvider::Gemini
    );
    assert_eq!(
        TranslateProvider::from_env_and_url(Some("relay"), DEFAULT_GEMINI_TRANSLATE_URL),
        TranslateProvider::Relay
    );
    assert!(DEFAULT_GEMINI_TRANSLATE_URL.ends_with("gemini-3.5-flash-lite:generateContent"));
}

#[test]
fn validate_security_requires_loopback_admin_origin() {
    let mut cfg = Config::from_env();
    cfg.is_production = false;
    cfg.public_url = "http://localhost:3000".to_string();

    for valid in [
        "http://localhost:8443",
        "http://127.0.0.1:8443",
        "http://[::1]:8443",
        "https://localhost:8443",
    ] {
        cfg.admin_origin = Some(valid.to_string());
        assert!(
            cfg.validate_security().is_ok(),
            "expected loopback origin {valid} to be accepted"
        );
    }

    for invalid in [
        "https://evil.example",
        "https://campus.example.edu",
        "http://10.0.0.5:8443",
        "http://localhost:8443/admin/ui",
        "http://localhost:8443?foo=1",
        "not-a-url",
    ] {
        cfg.admin_origin = Some(invalid.to_string());
        assert!(
            cfg.validate_security().is_err(),
            "expected non-loopback or invalid origin {invalid} to fail validate_security"
        );
    }
}

#[test]
fn discover_rejects_empty_tags_and_unknown_hiding_rules() {
    let mut cfg = Config::from_env();
    for invalid in [
        "[tags]",
        "[tags.ad]\ndescription = ' '",
        "[tags.ad]\ndescription = 'ad'\nhide_in = ['all']",
        "[tags.ad]\ndescription = 'ad'\nhide_on = ['discover']",
    ] {
        assert!(cfg.set_post_tags(invalid).is_err());
        assert!(cfg.post_tags.is_none());
    }
}
