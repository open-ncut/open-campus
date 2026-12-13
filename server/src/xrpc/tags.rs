use campus_core::tags::extract_inline_tags;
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
    let mut covered = Vec::new();
    if let Some(facets) = facets.and_then(|raw| serde_json::from_str::<Vec<Value>>(raw).ok()) {
        for facet in facets {
            let Some(features) = facet["features"].as_array() else {
                continue;
            };
            for feature in features {
                if feature["$type"] == "app.bsky.richtext.facet#tag"
                    && let Some(tag) = feature["tag"].as_str()
                {
                    add(tag);
                }
            }
            let index = &facet["index"];
            if let (Some(start), Some(end)) =
                (index["byteStart"].as_u64(), index["byteEnd"].as_u64())
                && start < end
                && end <= text.len() as u64
            {
                covered.push(start as usize..end as usize);
            }
        }
    }
    // Use text fallback outside facets so a tag with spaces is indexed only under its full name.
    for tag in extract_inline_tags(text) {
        if !covered.iter().any(|range| range.contains(&tag.byte_start)) {
            add(tag.name);
        }
    }
    tags
}
