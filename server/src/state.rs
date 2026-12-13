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
    pub(crate) translate_cache: Arc<crate::xrpc::translate::TranslateCache>,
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
            translate_cache: Arc::default(),
        }
    }

    pub(crate) async fn password_task<T>(
        &self,
        task: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> crate::error::AppResult<T>
    where
        T: Send + 'static,
    {
        let permit = self
            .password_semaphore
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| crate::error::AppError::internal("Password processing unavailable"))?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            task()
        })
        .await
        .map_err(|e| crate::error::AppError::internal(format!("Password worker failed: {e}")))?
        .map_err(crate::error::AppError::internal)
    }
}
