use serde_json::{Value, json};

pub const MAX_TAG_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineTag<'a> {
    pub byte_start: usize,
    pub byte_end: usize,
    pub name: &'a str,
}

/// Strip leading/trailing whitespace and any leading ASCII `#` or fullwidth `＃` markers.
#[must_use]
pub fn strip_tag_prefix(raw: &str) -> &str {
    raw.trim().trim_start_matches(['#', '＃']).trim_start()
}

/// Check whether `tag` (already stripped of `#`/`＃`) fits `ATProto` tag facet constraints.
#[must_use]
pub fn is_valid_tag_facet_value(tag: &str) -> bool {
    !tag.is_empty() && tag.chars().count() <= MAX_TAG_CHARS && !tag.chars().any(char::is_control)
}

/// Normalize a user/config tag by stripping `#` and `＃`, validating length/characters, and lowercasing.
#[must_use]
pub fn normalize_tag(raw: &str) -> Option<String> {
    let cleaned = strip_tag_prefix(raw);
    is_valid_tag_facet_value(cleaned).then(|| cleaned.to_lowercase())
}

/// Extract inline hashtags (`#tag`, `＃tag`, `#tag#`, `＃tag＃`) outside URLs with UTF-8 byte spans.
#[must_use]
pub fn extract_inline_tags(body: &str) -> Vec<InlineTag<'_>> {
    let mut out = Vec::new();
    let mut consumed = 0;
    for (start, marker) in body.match_indices(['#', '＃']) {
        if start < consumed {
            continue;
        }
        let name_start = start + marker.len();
        let tail = &body[name_start..];
        let name_end = tail
            .find(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '_' | '-')))
            .unwrap_or(tail.len());
        let name = &tail[..name_end];
        if !name.chars().any(char::is_alphanumeric)
            || name.chars().count() > MAX_TAG_CHARS
            || in_url(&body[..start])
        {
            continue;
        }
        consumed = name_start + name_end;
        if body[consumed..].starts_with(marker) {
            consumed += marker.len();
        }
        out.push(InlineTag {
            byte_start: start,
            byte_end: consumed,
            name,
        });
    }
    out
}

#[must_use]
pub fn tag_facet(start: usize, end: usize, name: &str) -> Value {
    json!({
        "index": { "byteStart": start, "byteEnd": end },
        "features": [{ "$type": "app.bsky.richtext.facet#tag", "tag": name }]
    })
}

#[must_use]
pub fn inline_tag_facets(body: &str) -> Vec<Value> {
    extract_inline_tags(body)
        .into_iter()
        .map(|tag| tag_facet(tag.byte_start, tag.byte_end, tag.name))
        .collect()
}

#[must_use]
pub fn in_url(before_marker: &str) -> bool {
    let token = before_marker
        .rsplit(|ch: char| ch.is_whitespace() || "，。；！？、".contains(ch))
        .next()
        .unwrap_or_default();
    token.contains("://")
        || token
            .trim_start_matches(['(', '[', '（'])
            .starts_with("www.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_ascii_and_fullwidth_hashes() {
        assert_eq!(normalize_tag(" #Market "), Some("market".into()));
        assert_eq!(normalize_tag("＃校园生活"), Some("校园生活".into()));
        assert_eq!(normalize_tag("#＃期末"), Some("期末".into()));
        assert_eq!(normalize_tag("###"), None);
        assert_eq!(normalize_tag("＃"), None);
        assert_eq!(normalize_tag("bad\ntag"), None);
        assert_eq!(normalize_tag(&"a".repeat(65)), None);
    }

    #[test]
    fn extracts_inline_tags_and_skips_url_fragments() {
        let body =
            "🦊看#失物招领#吧，＃校园_生活 https://example.org/#fragment (www.ncut.edu.cn/#top)";
        let tags = extract_inline_tags(body);
        let pairs: Vec<(&str, &str)> = tags
            .iter()
            .map(|t| (&body[t.byte_start..t.byte_end], t.name))
            .collect();
        assert_eq!(
            pairs,
            vec![("#失物招领#", "失物招领"), ("＃校园_生活", "校园_生活")]
        );
    }
}
