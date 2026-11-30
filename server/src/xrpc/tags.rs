use serde_json::Value;
use std::collections::HashMap;

/// Map each case-insensitive topic to its first spelling in this post.
pub(super) fn post_tags(text: &str, facets: Option<&str>) -> HashMap<String, String> {
    let mut tags = HashMap::new();
    let mut add = |tag: &str| {
        if !tag.is_empty() {
            tags.entry(tag.to_lowercase())
                .or_insert_with(|| tag.to_owned());
        }
    };
    visit_facet_tags(facets, &mut add);
    for tail in text.split('#').skip(1) {
        let end = tail
            .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(tail.len());
        add(&tail[..end]);
    }
    tags
}

pub(super) fn visit_facet_tags(facets: Option<&str>, mut add: impl FnMut(&str)) {
    if let Some(facets) = facets.and_then(|raw| serde_json::from_str::<Vec<Value>>(raw).ok()) {
        for feature in facets
            .iter()
            .filter_map(|f| f["features"].as_array())
            .flatten()
        {
            if feature["$type"] == "app.bsky.richtext.facet#tag"
                && let Some(tag) = feature["tag"].as_str()
            {
                add(tag);
            }
        }
    }
}
