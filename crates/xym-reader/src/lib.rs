mod client;
mod error;
mod model;

pub use crate::client::{DEFAULT_API_BASE, DEFAULT_SCHOOL_ID, Endpoints, SyncConfig, XymClient};
pub use crate::error::{Error, Result};
pub use crate::model::{
    Comment, DEFAULT_AUTHOR, FetchProgress, HotWord, Plate, Post, School, SearchHot, TimelinePage,
    Topic,
};
