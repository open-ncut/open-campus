mod schools;

pub use campus_core::plc::{DEFAULT_JWT_SECRET, derive_kek_from_secret};
pub use schools::{BUILTIN_XYM_SCHOOLS, BuiltinSchool};

use anyhow::{Context, Result, bail};
use campus_core::feeds::{
    DEFAULT_DLXY_SCHOOL_ID, DEFAULT_XYM_SCHOOL_ID, FEED_CAMPUS_WALL, FEED_XYM,
    is_reserved_system_feed_rkey,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

pub const DEFAULT_CONFIG_FILE: &str = "sources.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DriverKind {
    Dlxy,
    Xym,
}

impl DriverKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Dlxy => "dlxy",
            Self::Xym => "xym",
        }
    }

    #[must_use]
    pub const fn label_zh(self) -> &'static str {
        match self {
            Self::Dlxy => "哆啦校圈",
            Self::Xym => "校园喵",
        }
    }
}

impl fmt::Display for DriverKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for DriverKind {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "dlxy" | "xiaoquan" => Ok(Self::Dlxy),
            "xym" | "xiaoyuancat" => Ok(Self::Xym),
            other => bail!("unsupported driver '{other}'; expected 'dlxy' or 'xym'"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageConfig {
    pub db_path: PathBuf,
    pub blob_dir: PathBuf,
    pub public_url: String,
    pub domain: String,
    pub jwt_secret: Option<String>,
    pub key_secret: Option<String>,
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            db_path: PathBuf::from("server/data/open-campus.db"),
            blob_dir: PathBuf::from("server/data/blobs"),
            public_url: "http://localhost:3000".to_owned(),
            domain: "campus.local".to_owned(),
            jwt_secret: None,
            key_secret: None,
        }
    }
}

impl StorageConfig {
    /// Resolve relative `db_path` and `blob_dir` against the config file's parent directory.
    pub fn resolve_paths_relative_to(&mut self, config_dir: &Path) {
        if self.db_path.is_relative() {
            self.db_path = config_dir.join(&self.db_path);
        }
        if self.blob_dir.is_relative() {
            self.blob_dir = config_dir.join(&self.blob_dir);
        }
        self.public_url = self.public_url.trim_end_matches('/').to_owned();
    }

    #[must_use]
    pub fn effective_jwt_secret(&self) -> String {
        std::env::var("OPEN_CAMPUS_JWT_SECRET")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| self.jwt_secret.clone().filter(|v| !v.trim().is_empty()))
            .unwrap_or_else(|| DEFAULT_JWT_SECRET.to_owned())
    }

    #[must_use]
    pub fn effective_key_secret(&self) -> String {
        std::env::var("OPEN_CAMPUS_KEY_SECRET")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| self.key_secret.clone().filter(|v| !v.trim().is_empty()))
            .unwrap_or_else(|| self.effective_jwt_secret())
    }

    #[must_use]
    pub fn labeler_did(&self) -> String {
        campus_core::plc::labeler_did(&self.domain)
    }

    #[must_use]
    pub fn derive_kek(&self) -> [u8; 32] {
        derive_kek_from_secret(&self.effective_key_secret())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaConfig {
    pub download_images: bool,
    pub download_avatars: bool,
    pub max_image_bytes: usize,
    pub concurrency: usize,
    pub timeout_secs: u64,
}

impl Default for MediaConfig {
    fn default() -> Self {
        Self {
            download_images: true,
            download_avatars: true,
            max_image_bytes: 10 * 1024 * 1024,
            concurrency: 4,
            timeout_secs: 12,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncDefaults {
    pub default_interval_secs: u64,
    pub default_pages: usize,
    pub default_with_comments: bool,
    pub default_all_comment_pages: bool,
    pub rate_limit_ms: u64,
}

impl Default for SyncDefaults {
    fn default() -> Self {
        Self {
            default_interval_secs: 300,
            default_pages: 2,
            default_with_comments: true,
            default_all_comment_pages: true,
            rate_limit_ms: 400,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceConfig {
    pub driver: DriverKind,
    pub school_id: u64,
    pub school_name: String,
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    pub feed_rkey: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interval_secs: Option<u64>,
    /// Extra random delay added after each cycle, in seconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jitter_secs: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub with_comments: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_comment_pages: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

const fn default_true() -> bool {
    true
}

impl SourceConfig {
    #[must_use]
    pub fn effective_interval_secs(&self, defaults: &SyncDefaults) -> u64 {
        self.interval_secs
            .unwrap_or(defaults.default_interval_secs)
            .max(30)
    }

    #[must_use]
    pub fn effective_jitter_secs(&self) -> u64 {
        self.jitter_secs.unwrap_or(0).min(3600)
    }

    #[must_use]
    pub fn effective_pages(&self, defaults: &SyncDefaults) -> usize {
        self.pages.unwrap_or(defaults.default_pages).max(1)
    }

    #[must_use]
    pub fn effective_with_comments(&self, defaults: &SyncDefaults) -> bool {
        self.with_comments.unwrap_or(defaults.default_with_comments)
    }

    #[must_use]
    pub fn effective_all_comment_pages(&self, defaults: &SyncDefaults) -> bool {
        self.all_comment_pages
            .unwrap_or(defaults.default_all_comment_pages)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub storage: StorageConfig,
    pub media: MediaConfig,
    pub sync: SyncDefaults,
    pub sources: BTreeMap<String, SourceConfig>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut sources = BTreeMap::new();

        // Default enabled & pinned: North China University of Technology (北方工业大学)
        sources.insert(
            "ncut-dlxy".to_owned(),
            SourceConfig {
                driver: DriverKind::Dlxy,
                school_id: DEFAULT_DLXY_SCHOOL_ID,
                school_name: "北方工业大学".to_owned(),
                display_name: "哆啦校圈 (北方工业大学)".to_owned(),
                description: "来自哆啦校圈「北方工业大学」的实时同步内容".to_owned(),
                feed_rkey: FEED_CAMPUS_WALL.to_owned(),
                enabled: true,
                pinned: true,
                interval_secs: Some(300),
                jitter_secs: None,
                pages: Some(2),
                with_comments: Some(true),
                all_comment_pages: Some(true),
                logo_url: None,
                token: None,
            },
        );

        for school in BUILTIN_XYM_SCHOOLS {
            let is_ncut = school.school_id == DEFAULT_XYM_SCHOOL_ID;
            let feed_rkey = if is_ncut {
                FEED_XYM.to_owned()
            } else {
                format!("xym-{}", school.school_id)
            };
            let display_name = if is_ncut {
                format!("校园喵 ({})", school.name)
            } else {
                format!("校园喵 · {}", school.name)
            };
            let description = format!(
                "来自校园喵「{}」（{}）的实时同步内容",
                school.name, school.aliases
            );
            sources.insert(
                school.key.to_owned(),
                SourceConfig {
                    driver: DriverKind::Xym,
                    school_id: school.school_id,
                    school_name: school.name.to_owned(),
                    display_name,
                    description,
                    feed_rkey,
                    enabled: is_ncut,
                    pinned: is_ncut,
                    interval_secs: Some(if is_ncut { 900 } else { 600 }),
                    jitter_secs: is_ncut.then_some(300),
                    pages: Some(if is_ncut { 6 } else { 2 }),
                    with_comments: Some(!is_ncut),
                    all_comment_pages: Some(!is_ncut),
                    logo_url: (!school.logo_url.is_empty()).then(|| school.logo_url.to_owned()),
                    token: None,
                },
            );
        }

        Self {
            storage: StorageConfig::default(),
            media: MediaConfig::default(),
            sync: SyncDefaults::default(),
            sources,
        }
    }
}

impl AppConfig {
    pub fn load(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read config file {}", path.display()))?;
        let mut cfg: Self = toml::from_str(&raw)
            .with_context(|| format!("failed to parse TOML config {}", path.display()))?;
        cfg.validate()?;
        if let Some(dir) = path.parent()
            && !dir.as_os_str().is_empty()
        {
            cfg.storage.resolve_paths_relative_to(dir);
        }
        Ok(cfg)
    }

    pub fn load_raw(path: &Path) -> Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("failed to read config file {}", path.display()))?;
        let cfg: Self = toml::from_str(&raw)
            .with_context(|| format!("failed to parse TOML config {}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn save_atomic(&self, path: &Path) -> Result<()> {
        self.validate()?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create directory {}", parent.display()))?;
        }
        let body = toml::to_string_pretty(self).context("failed to serialize config to TOML")?;
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, body)
            .with_context(|| format!("failed to write temp config {}", tmp.display()))?;
        std::fs::rename(&tmp, path)
            .with_context(|| format!("failed to replace config {}", path.display()))?;
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        let mut seen_rkeys = HashSet::new();
        let mut seen_pairs = HashSet::new();
        for (key, src) in &self.sources {
            if key.trim().is_empty() {
                bail!("source key must not be empty");
            }
            if src.feed_rkey.trim().is_empty() {
                bail!("source '{key}' has empty feed_rkey");
            }
            if is_reserved_system_feed_rkey(&src.feed_rkey) {
                bail!("source '{key}' uses reserved feed_rkey '{}'", src.feed_rkey);
            }
            if !seen_rkeys.insert(src.feed_rkey.as_str()) {
                bail!("duplicate feed_rkey '{}' across sources", src.feed_rkey);
            }
            if !seen_pairs.insert((src.driver, src.school_id)) {
                bail!(
                    "duplicate ({}, school_id={}) pair in source '{key}'",
                    src.driver,
                    src.school_id
                );
            }
        }
        Ok(())
    }

    /// Returns enabled sources, optionally filtered by explicit source keys.
    pub fn select_sources(
        &self,
        names: &[String],
        all_enabled: bool,
    ) -> Result<Vec<(String, SourceConfig)>> {
        if !names.is_empty() {
            let mut out = Vec::with_capacity(names.len());
            for name in names {
                let Some(src) = self.sources.get(name) else {
                    bail!(
                        "unknown source '{name}'; run `campus-sync config list` to see configured sources"
                    );
                };
                out.push((name.clone(), src.clone()));
            }
            return Ok(out);
        }
        if all_enabled {
            return Ok(self
                .sources
                .iter()
                .filter(|(_, src)| src.enabled)
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect());
        }
        Ok(self
            .sources
            .iter()
            .filter(|(_, src)| src.enabled)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kek_contract_matches_open_campus_server() {
        assert_eq!(
            hex::encode(derive_kek_from_secret("test-key-secret")),
            "4a57e42f211e1a0cea7f22b4c6a7bf2695bdad3943f74dfecbc823d6a4bca870"
        );
    }

    #[test]
    fn default_config_enables_only_ncut_and_includes_15_xym_schools() {
        let cfg = AppConfig::default();
        cfg.validate().unwrap();

        let enabled: Vec<&str> = cfg
            .sources
            .iter()
            .filter(|(_, s)| s.enabled)
            .map(|(k, _)| k.as_str())
            .collect();
        assert_eq!(enabled, vec!["ncut-dlxy", "ncut-xym"]);

        assert_eq!(cfg.sources["ncut-dlxy"].school_id, 12);
        assert_eq!(cfg.sources["ncut-xym"].school_id, 3);
        assert!(cfg.sources["ncut-dlxy"].pinned);
        assert!(cfg.sources["ncut-xym"].pinned);

        let xym_count = cfg
            .sources
            .values()
            .filter(|s| s.driver == DriverKind::Xym)
            .count();
        assert_eq!(xym_count, 15);
        assert!(!cfg.sources["bupt-xym"].enabled);
        assert!(!cfg.sources["bupt-xym"].pinned);
        assert_eq!(cfg.sources["bupt-xym"].school_id, 15);
        assert_eq!(cfg.sources["bupt-xym"].feed_rkey, "xym-15");
    }

    #[test]
    fn toml_roundtrip_and_validation() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sources.toml");
        let cfg = AppConfig::default();
        cfg.save_atomic(&path).unwrap();

        let reloaded = AppConfig::load(&path).unwrap();
        assert_eq!(reloaded.sources.len(), cfg.sources.len());
        assert_eq!(reloaded.sources["ncut-xym"].school_id, 3);
    }

    #[test]
    fn rejects_reserved_or_duplicate_feed_rkeys() {
        let mut cfg = AppConfig::default();
        for reserved in ["discover", "all", "local", "hot-24h"] {
            cfg.sources.get_mut("bupt-xym").unwrap().feed_rkey = reserved.to_owned();
            assert!(cfg.validate().is_err());
        }

        let mut cfg2 = AppConfig::default();
        cfg2.sources.get_mut("bupt-xym").unwrap().feed_rkey = "xym".to_owned();
        assert!(cfg2.validate().is_err());
    }
}
