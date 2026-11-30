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
    let mut consumed = 0;
    for (start, marker) in text.match_indices(['#', '＃']) {
        if start < consumed
            || covered.iter().any(|range| range.contains(&start))
            || in_url(&text[..start])
        {
            continue;
        }
        let name_start = start + marker.len();
        let tail = &text[name_start..];
        let name_end = tail
            .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(tail.len());
        let name = &tail[..name_end];
        if name.chars().count() > 64 || !name.chars().any(char::is_alphanumeric) {
            continue;
        }
        consumed = name_start + name_end;
        if text[consumed..].starts_with(marker) {
            consumed += marker.len();
        }
        add(name);
    }
    tags
}

fn in_url(before_marker: &str) -> bool {
    let token = before_marker
        .rsplit(|ch: char| ch.is_whitespace() || "，。；！？、".contains(ch))
        .next()
        .unwrap_or_default();
    token.contains("://")
        || token
            .trim_start_matches(['(', '[', '（'])
            .starts_with("www.")
}
