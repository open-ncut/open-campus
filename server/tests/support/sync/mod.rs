mod dlxy;
mod identity;
mod xym;

pub(crate) use dlxy::ingest_dlxy_posts;
pub(crate) use xym::ingest_xym_posts;

#[derive(Debug, Clone)]
pub(crate) struct SyncReport {
    pub(crate) posts_upserted: usize,
    pub(crate) comments_upserted: usize,
}
