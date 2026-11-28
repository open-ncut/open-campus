use crate::config::Config;
use crate::db::Db;

#[derive(Clone)]
pub struct AppState {
    pub config: Config,
    pub db: Db,
    pub http: reqwest::Client,
}

impl AppState {
    pub fn new(config: Config, db: Db) -> Self {
        let http = reqwest::Client::builder()
            .user_agent("OpenCampus/0.1")
            .build()
            .expect("reqwest client");
        Self { config, db, http }
    }
}
