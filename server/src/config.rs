mod feeds;

pub(crate) use feeds::{FeedSort, FeedSpec};
use ring::hmac;
use std::{collections::BTreeMap, path::PathBuf, str::FromStr, sync::Arc};

pub const DEFAULT_JWT_SECRET: &str = "open-campus-dev-secret-change-in-production";
/// Default Dora Campus Circle (哆啦校圈) school id: North China University of Technology (北方工业大学).
pub const DEFAULT_DLXY_SCHOOL_ID: u64 = 12;
/// Default Campus Cat (校园喵) school id: North China University of Technology (北方工业大学).
pub const DEFAULT_XYM_SCHOOL_ID: u64 = 3;
/// Default author DID for admin-sent system notices (official Open Campus account).
pub const DEFAULT_SYSTEM_NOTICE_AUTHOR_DID: &str = "did:plc:vcwy72su266i5wui6gcaq5ru";

#[derive(Clone)]
pub struct MailConfig {
    pub from: String,
    /// Absolute path to a sendmail-compatible program. Used for local
    /// development and as a fallback when Resend is not configured.
    pub sendmail: Option<PathBuf>,
    /// Resend API key. Takes precedence over `sendmail` when set.
    pub resend_api_key: Option<String>,
    /// Resend API endpoint. Deployments without direct API egress can point
    /// this at a local relay such as the edge `/resend/` route.
    pub resend_url: String,
    /// Program used to POST to the Resend API.
    pub curl: PathBuf,
}

impl std::fmt::Debug for MailConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MailConfig")
            .field("from", &self.from)
            .field("sendmail", &self.sendmail)
            .field(
                "resend_api_key",
                &self.resend_api_key.as_ref().map(|_| "<redacted>"),
            )
            .field("resend_url", &self.resend_url)
            .field("curl", &self.curl)
            .finish()
    }
}

#[derive(Clone)]
pub struct TranslateConfig {
    /// HTTP endpoint (internal relay or adapter) accepting POST JSON
    /// `{text, targetLanguage, sourceLanguage?}` and returning
    /// `{translatedText, targetLanguage?, sourceLanguage?}`.
    pub url: String,
    /// Optional bearer token sent via `Authorization: Bearer <token>`.
    pub token: Option<String>,
    /// Program used to POST to the translation endpoint.
    pub curl: PathBuf,
}

impl std::fmt::Debug for TranslateConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TranslateConfig")
            .field("url", &self.url)
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("curl", &self.curl)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscoverMode {
    Ranked,
    Chronological,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RequireLogin {
    #[default]
    Off,
    On,
}

impl RequireLogin {
    pub fn parse(raw: &str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("off") {
            Self::Off
        } else if trimmed.eq_ignore_ascii_case("on") {
            Self::On
        } else if trimmed.eq_ignore_ascii_case("shadow") {
            tracing::warn!("OPEN_CAMPUS_REQUIRE_LOGIN=shadow has been removed; falling back to on");
            Self::On
        } else {
            tracing::warn!(
                value = %trimmed,
                "invalid OPEN_CAMPUS_REQUIRE_LOGIN value; falling back to off"
            );
            Self::Off
        }
    }
}

fn parse_enabled_flag(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.eq_ignore_ascii_case("on") || trimmed.eq_ignore_ascii_case("true") || trimmed == "1"
}

#[derive(Debug, Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub public_url: String,
    pub domain: String,
    pub service_did: String,
    pub db_path: PathBuf,
    pub blob_dir: PathBuf,
    pub admin_token: Option<String>,
    pub admin_origin: Option<String>,
    pub system_notice_author_did: String,
    pub push_worker_token: Option<String>,
    pub allowed_origins: Vec<String>,
    pub is_production: bool,
    pub sync_stale_minutes: i64,
    pub rate_limit_per_min: u32,
    pub auth_session_per_min: u32,
    pub invite_probe_per_min: u32,
    pub password_reset_per_min: u32,
    pub password_reset_per_email_daily: u32,
    pub share_daily_limit: u32,
    pub trusted_proxies: Vec<crate::security::IpCidr>,
    pub jwt_secret: String,
    pub key_secret: String,
    pub mail: Option<MailConfig>,
    pub translate: Option<TranslateConfig>,
    pub dlxy_school_id: u64,
    pub xym_school_id: u64,
    pub discover_mode: DiscoverMode,
    pub require_login: RequireLogin,
    pub invite_required: bool,
    pub(crate) feed_rules: Arc<BTreeMap<String, FeedSpec>>,
}

fn env_str(key: &str) -> Option<String> {
    std::env::var(key)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
}

fn env_parse<T: FromStr>(key: &str, default: T) -> T {
    env_str(key).and_then(|v| v.parse().ok()).unwrap_or(default)
}

impl Config {
    pub fn from_env() -> Self {
        let host = std::env::var("OPEN_CAMPUS_HOST").unwrap_or_else(|_| "0.0.0.0".into());
        let port: u16 = env_parse("OPEN_CAMPUS_PORT", 3000);
        let public_url = std::env::var("OPEN_CAMPUS_PUBLIC_URL")
            .unwrap_or_else(|_| format!("http://localhost:{port}"));
        let domain = std::env::var("OPEN_CAMPUS_DOMAIN").unwrap_or_else(|_| "campus.local".into());
        let service_did = std::env::var("OPEN_CAMPUS_SERVICE_DID")
            .unwrap_or_else(|_| format!("did:web:{domain}"));
        let data_dir =
            PathBuf::from(std::env::var("OPEN_CAMPUS_DATA_DIR").unwrap_or_else(|_| "data".into()));
        let db_path = std::env::var("OPEN_CAMPUS_DB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("open-campus.db"));
        let blob_dir = std::env::var("OPEN_CAMPUS_BLOB_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("blobs"));
        let jwt_secret =
            std::env::var("OPEN_CAMPUS_JWT_SECRET").unwrap_or_else(|_| DEFAULT_JWT_SECRET.into());
        let key_secret = env_str("OPEN_CAMPUS_KEY_SECRET").unwrap_or_else(|| jwt_secret.clone());
        let dlxy_school_id = env_parse("OPEN_CAMPUS_DLXY_SCHOOL_ID", DEFAULT_DLXY_SCHOOL_ID);
        let xym_school_id = env_parse("OPEN_CAMPUS_XYM_SCHOOL_ID", DEFAULT_XYM_SCHOOL_ID);
        let sendmail = std::env::var_os("OPEN_CAMPUS_SENDMAIL")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute());
        let resend_api_key = env_str("OPEN_CAMPUS_RESEND_API_KEY");
        let resend_url = env_str("OPEN_CAMPUS_RESEND_URL")
            .unwrap_or_else(|| "https://api.resend.com/emails".to_string());
        let curl = std::env::var_os("OPEN_CAMPUS_CURL")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("curl"));
        let mail = env_str("OPEN_CAMPUS_MAIL_FROM").map(|from| MailConfig {
            from,
            sendmail,
            resend_api_key,
            resend_url,
            curl: curl.clone(),
        });
        let translate_token = env_str("OPEN_CAMPUS_TRANSLATE_TOKEN");
        let translate = env_str("OPEN_CAMPUS_TRANSLATE_URL").map(|url| TranslateConfig {
            url,
            token: translate_token,
            curl,
        });
        let is_production = env_str("OPEN_CAMPUS_ENV").is_some_and(|env| {
            env.eq_ignore_ascii_case("prod") || env.eq_ignore_ascii_case("production")
        });
        // Production must fail closed if the deployment forgets the flag.
        // Local development and tests stay permissive by default.
        let require_login = std::env::var("OPEN_CAMPUS_REQUIRE_LOGIN")
            .ok()
            .map(|v| RequireLogin::parse(&v))
            .unwrap_or(if is_production {
                RequireLogin::On
            } else {
                RequireLogin::Off
            });
        let system_notice_author_did = env_str("OPEN_CAMPUS_SYSTEM_NOTICE_AUTHOR_DID")
            .unwrap_or_else(|| DEFAULT_SYSTEM_NOTICE_AUTHOR_DID.into());
        let invite_required = std::env::var("OPEN_CAMPUS_INVITE_REQUIRED")
            .ok()
            .map(|v| parse_enabled_flag(&v))
            .unwrap_or(is_production);

        Self {
            host,
            port,
            public_url: public_url.trim_end_matches('/').to_string(),
            domain,
            service_did,
            db_path,
            blob_dir,
            admin_token: env_str("OPEN_CAMPUS_ADMIN_TOKEN"),
            admin_origin: env_str("OPEN_CAMPUS_ADMIN_ORIGIN"),
            system_notice_author_did,
            push_worker_token: std::env::var("OPEN_CAMPUS_PUSH_WORKER_TOKEN")
                .ok()
                .filter(|s| !s.is_empty()),
            allowed_origins: std::env::var("OPEN_CAMPUS_ALLOWED_ORIGINS")
                .unwrap_or_default()
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            is_production,
            sync_stale_minutes: env_parse("OPEN_CAMPUS_SYNC_STALE_MINUTES", 15i64).max(1),
            rate_limit_per_min: env_parse("OPEN_CAMPUS_RATE_LIMIT_PER_MIN", 60),
            auth_session_per_min: env_parse("OPEN_CAMPUS_AUTH_SESSION_PER_MIN", 30),
            invite_probe_per_min: env_parse("OPEN_CAMPUS_INVITE_PROBE_PER_MIN", 15),
            password_reset_per_min: env_parse("OPEN_CAMPUS_PASSWORD_RESET_PER_MIN", 20),
            password_reset_per_email_daily: env_parse(
                "OPEN_CAMPUS_PASSWORD_RESET_PER_EMAIL_DAILY",
                3,
            ),
            share_daily_limit: env_parse("OPEN_CAMPUS_SHARE_DAILY_LIMIT", 20i64).clamp(0, 1000)
                as u32,
            trusted_proxies: match std::env::var("OPEN_CAMPUS_TRUSTED_PROXIES") {
                Ok(raw) if !raw.trim().is_empty() => raw
                    .split(',')
                    .filter_map(|item| {
                        let trimmed = item.trim();
                        if trimmed.is_empty() {
                            return None;
                        }
                        let parsed = crate::security::IpCidr::parse(trimmed);
                        if parsed.is_none() {
                            tracing::warn!(
                                entry = %trimmed,
                                "ignoring invalid OPEN_CAMPUS_TRUSTED_PROXIES entry"
                            );
                        }
                        parsed
                    })
                    .collect(),
                _ => crate::security::default_trusted_proxies(),
            },
            jwt_secret,
            key_secret,
            mail,
            translate,
            dlxy_school_id,
            xym_school_id,
            discover_mode: match std::env::var("OPEN_CAMPUS_DISCOVER_MODE").as_deref() {
                Ok("chronological") => DiscoverMode::Chronological,
                Ok("shadow") => {
                    tracing::warn!(
                        "OPEN_CAMPUS_DISCOVER_MODE=shadow has been removed; falling back to ranked"
                    );
                    DiscoverMode::Ranked
                }
                _ => DiscoverMode::Ranked,
            },
            require_login,
            invite_required,
            feed_rules: Arc::default(),
        }
    }

    pub(crate) fn local_development(&self) -> bool {
        !self.is_production && crate::security::is_loopback_url(&self.public_url)
    }

    pub fn validate_security(&self) -> Result<(), String> {
        if !self.local_development() {
            if self.jwt_secret == DEFAULT_JWT_SECRET || self.jwt_secret.len() < 32 {
                return Err("Set OPEN_CAMPUS_JWT_SECRET to a non-default secret of at least 32 bytes for a production or non-loopback server".into());
            }
            if self.key_secret == DEFAULT_JWT_SECRET
                || self.key_secret.len() < 32
                || self.key_secret == self.jwt_secret
            {
                return Err("Set OPEN_CAMPUS_KEY_SECRET to a distinct non-default secret of at least 32 bytes for a production or non-loopback server".into());
            }
        }
        if self
            .push_worker_token
            .as_ref()
            .is_some_and(|token| token.len() < 32 || token.bytes().any(|b| !b.is_ascii_graphic()))
        {
            return Err("OPEN_CAMPUS_PUSH_WORKER_TOKEN must have at least 32 printable ASCII bytes without spaces".into());
        }
        if let Some(ref raw) = self.admin_origin {
            let valid = crate::security::canonical_origin(raw, false).is_some()
                && crate::security::is_loopback_url(raw);
            if !valid {
                return Err(
                    "OPEN_CAMPUS_ADMIN_ORIGIN must be a loopback origin (e.g. http://localhost:8443 or http://127.0.0.1:8443)"
                        .into(),
                );
            }
        }
        Ok(())
    }

    pub fn feed_uri(&self, name: &str) -> String {
        format!("at://{}/app.bsky.feed.generator/{name}", self.service_did)
    }

    pub(crate) fn service_handle(&self) -> String {
        format!("system.{}", self.domain)
    }

    pub fn labeler_did(&self) -> String {
        format!("did:web:labeler.{}", self.domain)
    }

    pub fn derive_kek(&self) -> [u8; 32] {
        derive_kek_from_secret(&self.key_secret)
    }

    pub fn blob_url(&self, cid: &str) -> String {
        format!("{}/blobs/{cid}", self.public_url)
    }

    /// Resolve a stored media reference to a local blob URL.
    pub fn local_asset_url(&self, raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        let no_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);
        if crate::cid::is_valid_cid_v1_raw(no_query) {
            return Some(self.blob_url(no_query));
        }
        if let Some(cid) = no_query.strip_prefix("cid:") {
            return crate::cid::is_valid_cid_v1_raw(cid).then(|| self.blob_url(cid));
        }
        if let Some(cid) = no_query.strip_prefix("/blobs/") {
            return crate::cid::is_valid_cid_v1_raw(cid).then(|| self.blob_url(cid));
        }
        let prefix = format!("{}/blobs/", self.public_url);
        if let Some(cid) = no_query.strip_prefix(&prefix) {
            return crate::cid::is_valid_cid_v1_raw(cid).then(|| self.blob_url(cid));
        }
        None
    }
}

/// Derive the PLC key-encryption key from the site secret. This is a contract
/// with campus-sync; both crates pin the same vector in tests.
pub fn derive_kek_from_secret(secret: &str) -> [u8; 32] {
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let tag = hmac::sign(&key, b"open-campus:plc-kek:v1");
    let mut out = [0u8; 32];
    out.copy_from_slice(tag.as_ref());
    out
}

#[cfg(test)]
mod tests {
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
    fn translate_config_redacts_token_and_defaults_none() {
        let cfg = Config::from_env();
        if std::env::var_os("OPEN_CAMPUS_TRANSLATE_URL").is_none() {
            assert!(cfg.translate.is_none());
        }
        let translate = TranslateConfig {
            url: "http://127.0.0.1:8081/translate".into(),
            token: Some("super-secret-token".into()),
            curl: PathBuf::from("curl"),
        };
        let debug = format!("{translate:?}");
        assert!(!debug.contains("super-secret-token"), "{debug}");
        assert!(debug.contains("<redacted>"), "{debug}");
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
}
