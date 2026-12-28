mod feeds;
mod post_tags;
#[cfg(test)]
mod tests;

pub use campus_core::feeds::{DEFAULT_DLXY_SCHOOL_ID, DEFAULT_XYM_SCHOOL_ID};
pub use campus_core::plc::{DEFAULT_JWT_SECRET, derive_kek_from_secret};
pub(crate) use feeds::{FeedSort, FeedSpec};
pub(crate) use post_tags::PostTags;
use std::{collections::BTreeMap, path::PathBuf, str::FromStr, sync::Arc};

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

pub const DEFAULT_GEMINI_TRANSLATE_URL: &str =
    "https://generativelanguage.googleapis.com/v1beta/models/gemini-3.5-flash-lite:generateContent";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TranslateProvider {
    #[default]
    Relay,
    Gemini,
}

impl TranslateProvider {
    pub fn from_env_and_url(raw_provider: Option<&str>, url: &str) -> Self {
        if let Some(raw) = raw_provider.map(str::trim).filter(|s| !s.is_empty()) {
            if raw.eq_ignore_ascii_case("gemini") {
                return Self::Gemini;
            }
            if raw.eq_ignore_ascii_case("relay") {
                return Self::Relay;
            }
            tracing::warn!(
                value = %raw,
                "invalid OPEN_CAMPUS_TRANSLATE_PROVIDER value; inferring from URL"
            );
        }
        if url.to_ascii_lowercase().contains(":generatecontent") {
            Self::Gemini
        } else {
            Self::Relay
        }
    }
}

#[derive(Clone)]
pub struct TranslateConfig {
    /// Upstream translation protocol (`Relay` or `Gemini`).
    pub provider: TranslateProvider,
    /// HTTP endpoint (internal relay or Gemini `generateContent` endpoint).
    pub url: String,
    /// Optional bearer token (Relay) or API key (Gemini `x-goog-api-key`).
    pub token: Option<String>,
    /// Program used to POST to the translation endpoint.
    pub curl: PathBuf,
}

impl TranslateConfig {
    pub(crate) fn gemini_key(&self) -> Option<&str> {
        self.token.as_deref().map(str::trim).filter(|key| {
            self.provider == TranslateProvider::Gemini
                && !self.url.trim().is_empty()
                && !key.is_empty()
                && !key.contains(['\r', '\n'])
        })
    }
}

impl std::fmt::Debug for TranslateConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TranslateConfig")
            .field("provider", &self.provider)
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
    pub ota_dir: PathBuf,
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
    pub discover_include_synced: bool,
    post_tags: Option<Arc<PostTags>>,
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
        let ota_dir = std::env::var("OPEN_CAMPUS_OTA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("ota"));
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
        let translate_provider = env_str("OPEN_CAMPUS_TRANSLATE_PROVIDER");
        let translate_token = env_str("OPEN_CAMPUS_TRANSLATE_TOKEN");
        let translate = match env_str("OPEN_CAMPUS_TRANSLATE_URL") {
            Some(url) => {
                let provider =
                    TranslateProvider::from_env_and_url(translate_provider.as_deref(), &url);
                Some(TranslateConfig {
                    provider,
                    url,
                    token: translate_token,
                    curl,
                })
            }
            None if translate_provider
                .as_deref()
                .is_some_and(|p| p.eq_ignore_ascii_case("gemini"))
                && translate_token.is_some() =>
            {
                Some(TranslateConfig {
                    provider: TranslateProvider::Gemini,
                    url: DEFAULT_GEMINI_TRANSLATE_URL.to_string(),
                    token: translate_token,
                    curl,
                })
            }
            None => None,
        };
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
        let discover_mode = match std::env::var("OPEN_CAMPUS_DISCOVER_MODE").as_deref() {
            Ok("chronological") => DiscoverMode::Chronological,
            Ok("shadow") => {
                tracing::warn!(
                    "OPEN_CAMPUS_DISCOVER_MODE=shadow has been removed; falling back to ranked"
                );
                DiscoverMode::Ranked
            }
            _ => DiscoverMode::Ranked,
        };
        let invite_required = std::env::var("OPEN_CAMPUS_INVITE_REQUIRED")
            .ok()
            .map(|v| parse_enabled_flag(&v))
            .unwrap_or(is_production);

        let mut cfg = Self {
            host,
            port,
            public_url: public_url.trim_end_matches('/').to_string(),
            domain,
            service_did,
            db_path,
            blob_dir,
            ota_dir,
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
            discover_mode,
            discover_include_synced: std::env::var("OPEN_CAMPUS_DISCOVER_INCLUDE_SYNCED")
                .ok()
                .map(|v| parse_enabled_flag(&v))
                .unwrap_or(discover_mode == DiscoverMode::Ranked),
            post_tags: None,
            require_login,
            invite_required,
            feed_rules: Arc::default(),
        };
        if let Some(path) = env_str("OPEN_CAMPUS_POST_TAGS")
            && let Err(error) = std::fs::read_to_string(path)
                .map_err(|e| e.to_string())
                .and_then(|contents| cfg.set_post_tags(&contents))
        {
            tracing::warn!(%error, "Post tags unavailable, disabling Discover mirrors");
        }
        cfg.discover_include_synced = cfg.discover_tag_version().is_some();
        cfg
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
        campus_core::plc::labeler_did(&self.domain)
    }

    pub fn derive_kek(&self) -> [u8; 32] {
        derive_kek_from_secret(&self.key_secret)
    }

    pub fn blob_url(&self, cid: &str) -> String {
        format!("{}/blobs/{cid}", self.public_url)
    }

    /// Resolve a stored media reference to a local blob URL.
    pub fn local_asset_url(&self, raw: &str) -> Option<String> {
        campus_core::cid::extract_local_blob_cid(raw, &self.public_url)
            .map(|cid| self.blob_url(cid))
    }
}
