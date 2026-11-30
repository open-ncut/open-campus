use super::query::FacetFilters;
use crate::views::{PostRow, get_user_by_actor};
use crate::xrpc::post_features::{object_array, quote_ref, stored_record};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashSet;
use url::Url;

pub(super) struct FacetMatcher<'a> {
    filters: &'a FacetFilters,
    mention_include: HashSet<String>,
    mention_exclude: HashSet<String>,
}

impl<'a> FacetMatcher<'a> {
    pub(super) fn new(
        conn: &Connection,
        filters: &'a FacetFilters,
        viewer: Option<&str>,
    ) -> rusqlite::Result<Self> {
        Ok(Self {
            filters,
            mention_include: mention_dids(conn, &filters.mentions.include, viewer)?,
            mention_exclude: mention_dids(conn, &filters.mentions.exclude, viewer)?,
        })
    }

    pub(super) fn matches(&self, conn: &Connection, post: &PostRow) -> rusqlite::Result<bool> {
        let filters = self.filters;
        let match_mentions = !filters.mentions.is_empty();
        let match_links = !filters.urls.is_empty() || !filters.domains.is_empty();
        if match_mentions || match_links {
            let facets: Vec<Value> = post
                .facets_json
                .as_deref()
                .and_then(|json| serde_json::from_str(json).ok())
                .unwrap_or_default();
            let features = || {
                facets
                    .iter()
                    .flat_map(|facet| object_array(facet, "features"))
            };
            if match_mentions {
                let mentions = features()
                    .filter(|feature| feature["$type"] == "app.bsky.richtext.facet#mention")
                    .filter_map(|feature| feature["did"].as_str());
                let mut included = filters.mentions.include.is_empty();
                for did in mentions {
                    if self.mention_exclude.contains(did) {
                        return Ok(false);
                    }
                    included |= self.mention_include.contains(did);
                }
                if !included {
                    return Ok(false);
                }
            }
            if match_links {
                let external = post
                    .embed_json
                    .as_deref()
                    .and_then(|json| serde_json::from_str::<Value>(json).ok());
                let links: Vec<_> = features()
                    .filter(|feature| feature["$type"] == "app.bsky.richtext.facet#link")
                    .filter_map(|feature| feature["uri"].as_str())
                    .chain(external.as_ref().and_then(external_link))
                    .filter_map(|uri| Url::parse(uri).ok())
                    .collect();
                if !filters
                    .urls
                    .matches(|value| links.iter().any(|link| link.as_str() == value))
                    || !filters.domains.matches(|value| {
                        links.iter().any(|link| {
                            link.domain()
                                .is_some_and(|domain| domain_matches(domain, value))
                                || link.host_str() == Some(value)
                        })
                    })
                {
                    return Ok(false);
                }
            }
        }
        if filters.languages.is_empty() && filters.embeds.is_empty() {
            return Ok(true);
        }
        let record = stored_record(conn, &post.uri)?.unwrap_or(Value::Null);
        let languages: Vec<_> = object_array(&record, "langs")
            .filter_map(Value::as_str)
            .map(str::to_ascii_lowercase)
            .collect();
        let embedded_uri = quote_ref(&record).map(|(uri, _)| uri);
        Ok(filters.languages.matches(|value| {
            languages.iter().any(|language| {
                language == value
                    || language
                        .strip_prefix(value)
                        .is_some_and(|suffix| suffix.starts_with('-'))
            })
        }) && filters.embeds.matches(|value| embedded_uri == Some(value)))
    }
}

fn mention_dids(
    conn: &Connection,
    actors: &[String],
    viewer: Option<&str>,
) -> rusqlite::Result<HashSet<String>> {
    let mut dids = HashSet::new();
    for actor in actors {
        if actor == "me" {
            dids.extend(viewer.map(str::to_owned));
        } else if let Some(user) = get_user_by_actor(conn, actor)? {
            dids.insert(user.did);
        } else if actor.starts_with("did:") {
            dids.insert(actor.clone());
        }
    }
    Ok(dids)
}

fn external_link(embed: &Value) -> Option<&str> {
    match embed["$type"].as_str()? {
        "app.bsky.embed.external" => embed["external"]["uri"].as_str(),
        "app.bsky.embed.recordWithMedia" => external_link(&embed["media"]),
        _ => None,
    }
}

fn domain_matches(domain: &str, suffix: &str) -> bool {
    let domain = domain.trim_end_matches('.');
    domain == suffix
        || domain
            .strip_suffix(suffix)
            .is_some_and(|prefix| prefix.ends_with('.'))
}
