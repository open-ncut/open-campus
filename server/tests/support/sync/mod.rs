mod dlxy;
mod identity;
mod xym;

use serde::Serialize;

pub(crate) use dlxy::ingest_dlxy_posts;
pub(crate) use xym::ingest_xym_posts;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SyncReport {
    posts_fetched: usize,
    pub(crate) posts_upserted: usize,
    pub(crate) comments_upserted: usize,
    warnings: Vec<String>,
}
