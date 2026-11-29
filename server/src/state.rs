use crate::config::Config;
use crate::db::Db;
use std::sync::Arc;
use tokio::sync::Semaphore;

const PASSWORD_HASH_CONCURRENCY: usize = 8;

#[derive(Clone)]
pub struct AppState {
    pub config: Config,
    pub db: Db,
    pub password_semaphore: Arc<Semaphore>,
}

impl AppState {
    pub fn new(config: Config, db: Db) -> Self {
        Self {
            config,
            db,
            password_semaphore: Arc::new(Semaphore::new(PASSWORD_HASH_CONCURRENCY)),
        }
    }
}
