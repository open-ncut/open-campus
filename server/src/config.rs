use sha2::{Digest, Sha256};
use std::path::PathBuf;

pub const DEFAULT_JWT_SECRET: &str = "open-campus-dev-secret-change-in-production";

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        key_block[..32].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let outer_digest = outer.finalize();

    let mut out = [0u8; 32];
    out.copy_from_slice(&outer_digest);
    out
}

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
    pub admin_token: Option<String>,
    pub dlxy_enabled: bool,
    pub dlxy_sync_interval_secs: u64,
    pub dlxy_initial_pages: usize,
    pub dlxy_school_id: u64,
    pub xym_enabled: bool,
    pub xym_sync_interval_secs: u64,
    pub xym_initial_pages: usize,
    pub xym_school_id: u64,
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
        let jwt_secret =
            std::env::var("OPEN_CAMPUS_JWT_SECRET").unwrap_or_else(|_| DEFAULT_JWT_SECRET.into());
        let admin_token = std::env::var("OPEN_CAMPUS_ADMIN_TOKEN")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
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
        let xym_enabled = std::env::var("OPEN_CAMPUS_XYM_ENABLED")
            .map(|v| v != "0" && v.to_lowercase() != "false")
            .unwrap_or(true);
        let xym_sync_interval_secs: u64 = std::env::var("OPEN_CAMPUS_XYM_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(300);
        let xym_initial_pages: usize = std::env::var("OPEN_CAMPUS_XYM_INITIAL_PAGES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(2);
        let xym_school_id: u64 = std::env::var("OPEN_CAMPUS_XYM_SCHOOL_ID")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1);

        Self {
            host,
            port,
            public_url: public_url.trim_end_matches('/').to_string(),
            domain,
            service_did,
            db_path,
            blob_dir,
            jwt_secret,
            admin_token,
            dlxy_enabled,
            dlxy_sync_interval_secs,
            dlxy_initial_pages,
            dlxy_school_id,
            xym_enabled,
            xym_sync_interval_secs,
            xym_initial_pages,
            xym_school_id,
        }
    }

    pub fn feed_uri(&self, name: &str) -> String {
        format!("at://{}/app.bsky.feed.generator/{name}", self.service_did)
    }

    pub fn blob_url(&self, cid: &str) -> String {
        format!("{}/blobs/{cid}", self.public_url)
    }

    fn sign_proxy_image_url(&self, raw_url: &str) -> String {
        let mac = hmac_sha256(self.jwt_secret.as_bytes(), raw_url.as_bytes());
        hex::encode(&mac[..16])
    }

    pub fn verify_proxy_image_sig(&self, raw_url: &str, sig: &str) -> bool {
        let expected = self.sign_proxy_image_url(raw_url);
        constant_time_eq(expected.as_bytes(), sig.as_bytes())
    }

    pub fn proxy_image_url(&self, raw_url: &str) -> String {
        let sig = self.sign_proxy_image_url(raw_url);
        format!(
            "{}/proxy/image?url={}&sig={}",
            self.public_url,
            urlencoding::encode(raw_url),
            sig
        )
    }
}
