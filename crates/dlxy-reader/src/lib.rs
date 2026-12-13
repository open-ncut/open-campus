mod error;
mod model;
mod xiaoquan;

pub use crate::error::{Error, Result};
pub use crate::model::{
    Comment, DEFAULT_AUTHOR, FetchProgress, FreshKeyInfo, HotPost, Post, TimelinePage, Topic,
};
pub use crate::xiaoquan::{DEFAULT_SCHOOL_ID, Endpoints, SyncConfig, XiaoquanClient};
