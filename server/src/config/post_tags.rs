use super::{Config, TranslateConfig};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, sync::Arc};

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PostTags {
    pub tags: BTreeMap<String, Tag>,
    #[serde(skip)]
    pub version: String,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tag {
    description: String,
    #[serde(default)]
    hide_in: Vec<Surface>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Surface {
    Discover,
}

impl Tag {
    pub fn hide_in_discover(&self) -> bool {
        self.hide_in.iter().any(|s| matches!(s, Surface::Discover))
    }
}

impl Config {
    pub fn set_post_tags(&mut self, toml: &str) -> Result<(), String> {
        self.post_tags = None;
        let mut rules: PostTags =
            toml::from_str(toml).map_err(|e| format!("invalid post tags: {e}"))?;
        if rules.tags.is_empty()
            || rules.tags.iter().any(|(name, tag)| {
                name.trim().is_empty() || name != name.trim() || tag.description.trim().is_empty()
            })
        {
            return Err("expected at least one tag with nonempty names and descriptions".into());
        }
        // Hash parsed definitions in stable name order. Comments and whitespace don't invalidate tags.
        rules.version = hex::encode(Sha256::digest(
            serde_json::to_vec(&rules).expect("serializable rules"),
        ));
        self.post_tags = Some(Arc::new(rules));
        Ok(())
    }

    pub(crate) fn discover_tagger(&self) -> Option<(&TranslateConfig, &PostTags)> {
        if !self.discover_include_synced {
            return None;
        }
        let provider = self.translate.as_ref()?;
        provider.gemini_key()?;
        Some((provider, self.post_tags.as_deref()?))
    }

    pub fn discover_tag_version(&self) -> Option<&str> {
        self.discover_tagger()
            .map(|(_, rules)| rules.version.as_str())
    }
}
