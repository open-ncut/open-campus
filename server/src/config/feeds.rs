use super::Config;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, num::NonZeroU32, path::Path, sync::Arc};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FeedRules {
    #[serde(default)]
    feeds: Vec<FeedSpec>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FeedSpec {
    pub key: String,
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    pub school: Option<SchoolIds>,
    pub source: Option<FeedSource>,
    pub tag: Option<String>,
    pub hours: Option<NonZeroU32>,
    #[serde(default)]
    pub sort: FeedSort,
    #[serde(skip)]
    pub version: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SchoolIds {
    pub dlxy: Option<i64>,
    pub xym: Option<i64>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FeedSource {
    Dlxy,
    Xym,
    Local,
}

impl FeedSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dlxy => "dlxy",
            Self::Xym => "xym",
            Self::Local => "local",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum FeedSort {
    #[default]
    Newest,
    Oldest,
}

impl Config {
    pub fn load_feed_rules(&mut self, path: &Path) -> Result<(), String> {
        std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|text| self.set_feed_rules(&text))
            .map_err(|e| format!("feed rules {}: {e}", path.display()))
    }

    pub fn set_feed_rules(&mut self, text: &str) -> Result<(), String> {
        let rules: FeedRules = toml::from_str(text).map_err(|e| e.to_string())?;
        let mut feeds = BTreeMap::new();
        for mut feed in rules.feeds {
            feed.validate()?;
            feed.version = hex::encode(Sha256::digest(
                serde_json::to_vec(&feed).map_err(|e| e.to_string())?,
            ));
            let key = feed.key.clone();
            if feeds.insert(key.clone(), feed).is_some() {
                return Err(format!("duplicate feed key {key:?}"));
            }
        }
        self.feed_rules = Arc::new(feeds);
        Ok(())
    }
}

impl FeedSpec {
    fn validate(&mut self) -> Result<(), String> {
        if !(1..=512).contains(&self.key.len())
            || !self
                .key
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(format!("invalid feed key {:?}", self.key));
        }
        if crate::views::is_builtin_feed(&self.key) {
            return Err(format!("reserved feed key {:?}", self.key));
        }
        if self.display_name.trim().is_empty() {
            return Err(format!("feed {:?} needs a display name", self.key));
        }
        if let Some(school) = &self.school
            && ((school.dlxy.is_none() && school.xym.is_none())
                || school.dlxy.is_some_and(|id| id <= 0)
                || school.xym.is_some_and(|id| id <= 0))
        {
            return Err(format!("feed {:?} needs positive school IDs", self.key));
        }
        if let Some(tag) = &mut self.tag {
            *tag = tag.trim().trim_start_matches('#').to_lowercase();
            if tag.is_empty() {
                return Err(format!("feed {:?} has an empty tag", self.key));
            }
        }
        Ok(())
    }
}
