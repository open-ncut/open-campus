use crate::config::Config;
use crate::db::Db;
use std::sync::Arc;
use tokio::sync::Semaphore;

const PASSWORD_HASH_CONCURRENCY: usize = 8;

#[derive(Clone)]
pub struct AppState {
    pub config: Config,
    pub db: Db,
    pub rate_limiter: Arc<crate::security::RateLimiter>,
    pub auth_session_limiter: Arc<crate::security::RateLimiter>,
    pub invite_probe_limiter: Arc<crate::security::RateLimiter>,
    pub password_reset_limiter: Arc<crate::security::RateLimiter>,
    pub password_reset_daily_limiter: Arc<crate::security::DailyLimiter>,
    pub share_daily_limiter: Arc<crate::security::DailyLimiter>,
    pub password_semaphore: Arc<Semaphore>,
    pub(crate) discover_snapshots: Arc<crate::xrpc::discover::Snapshots>,
}

impl AppState {
    pub fn new(config: Config, db: Db) -> Self {
        let rate_limiter = Arc::new(crate::security::RateLimiter::new(config.rate_limit_per_min));
        let auth_session_limiter = Arc::new(crate::security::RateLimiter::new(
            config.auth_session_per_min,
        ));
        let invite_probe_limiter = Arc::new(crate::security::RateLimiter::new(
            config.invite_probe_per_min,
        ));
        let password_reset_limiter = Arc::new(crate::security::RateLimiter::new(
            config.password_reset_per_min,
        ));
        let password_reset_daily_limiter = Arc::new(crate::security::DailyLimiter::new(
            config.password_reset_per_email_daily,
        ));
        let share_daily_limiter =
            Arc::new(crate::security::DailyLimiter::new(config.share_daily_limit));
        Self {
            config,
            db,
            rate_limiter,
            auth_session_limiter,
            invite_probe_limiter,
            password_reset_limiter,
            password_reset_daily_limiter,
            share_daily_limiter,
            password_semaphore: Arc::new(Semaphore::new(PASSWORD_HASH_CONCURRENCY)),
            discover_snapshots: Arc::default(),
        }
    }
}
