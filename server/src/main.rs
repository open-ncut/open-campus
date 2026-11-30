use open_campus_server::{config::Config, db::Db, security, state::AppState, xrpc};
use std::net::SocketAddr;
use tower_http::trace::TraceLayer;
use tracing::info;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "open_campus_server=info,tower_http=info".into()),
        )
        .init();

    let cfg = Config::from_env();
    cfg.validate_security()?;
    let db = Db::open(&cfg.db_path)
        .map_err(|e| format!("open database {}: {e}", cfg.db_path.display()))?;
    db.migrate_legacy_identities(&cfg);
    let state = AppState::new(cfg.clone(), db);

    let app = xrpc::build_router(state)
        .layer(security::build_cors_layer(&cfg))
        .layer(TraceLayer::new_for_http());

    let addr: SocketAddr = format!("{}:{}", cfg.host, cfg.port).parse()?;
    info!(
        "Open Campus XRPC server listening on http://{addr} (public_url={}, domain={})",
        cfg.public_url, cfg.domain
    );

    let listener = tokio::net::TcpListener::bind(addr).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
