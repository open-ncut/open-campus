use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    pub host: String,
    pub port: u16,
    pub public_url: String,
    pub domain: String,
    pub service_did: String,
    pub db_path: PathBuf,
    pub blob_dir: PathBuf,
    pub jwt_secret: String,
    pub dlxy_enabled: bool,
    pub dlxy_sync_interval_secs: u64,
    pub dlxy_initial_pages: usize,
    pub dlxy_school_id: u64,
}

impl Config {
    pub fn from_env() -> Self {
        let host = std::env::var("OPEN_CAMPUS_HOST").unwrap_or_else(|_| "0.0.0.0".into());
        let port: u16 = std::env::var("OPEN_CAMPUS_PORT")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3000);
        let public_url = std::env::var("OPEN_CAMPUS_PUBLIC_URL")
            .unwrap_or_else(|_| format!("http://localhost:{port}"));
        let domain = std::env::var("OPEN_CAMPUS_DOMAIN").unwrap_or_else(|_| "campus.local".into());
        let service_did = std::env::var("OPEN_CAMPUS_SERVICE_DID")
            .unwrap_or_else(|_| format!("did:web:{domain}"));
        let data_dir =
            PathBuf::from(std::env::var("OPEN_CAMPUS_DATA_DIR").unwrap_or_else(|_| "data".into()));
        let db_path = std::env::var("OPEN_CAMPUS_DB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("open-campus.db"));
        let blob_dir = std::env::var("OPEN_CAMPUS_BLOB_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| data_dir.join("blobs"));
        let jwt_secret = std::env::var("OPEN_CAMPUS_JWT_SECRET")
            .unwrap_or_else(|_| "open-campus-dev-secret-change-in-production".into());
        let dlxy_enabled = std::env::var("OPEN_CAMPUS_DLXY_ENABLED")
            .map(|v| v != "0" && v.to_lowercase() != "false")
            .unwrap_or(true);
        let dlxy_sync_interval_secs: u64 = std::env::var("OPEN_CAMPUS_DLXY_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(300);
        let dlxy_initial_pages: usize = std::env::var("OPEN_CAMPUS_DLXY_INITIAL_PAGES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(2);
        let dlxy_school_id: u64 = std::env::var("OPEN_CAMPUS_DLXY_SCHOOL_ID")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(12);

        Self {
            host,
            port,
            public_url: public_url.trim_end_matches('/').to_string(),
            domain,
            service_did,
            db_path,
            blob_dir,
            jwt_secret,
            dlxy_enabled,
            dlxy_sync_interval_secs,
            dlxy_initial_pages,
            dlxy_school_id,
        }
    }

    pub fn feed_uri(&self, name: &str) -> String {
        format!("at://{}/app.bsky.feed.generator/{name}", self.service_did)
    }

    pub fn blob_url(&self, cid: &str) -> String {
        format!("{}/blobs/{cid}", self.public_url)
    }

    pub fn proxy_image_url(&self, raw_url: &str) -> String {
        format!(
            "{}/proxy/image?url={}",
            self.public_url,
            urlencoding::encode(raw_url)
        )
    }
}
