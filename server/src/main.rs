mod cli;

use open_campus_server::{config::Config, db::Db, security, state::AppState, xrpc};
use std::{net::SocketAddr, path::Path, process::ExitCode};
use tower_http::trace::TraceLayer;
use tracing::info;

pub(crate) const USAGE: &str = "\
Usage:
  open-campus-server
  open-campus-server admin list
  open-campus-server admin add <did> [--note <text>] [--actor <text>]
  open-campus-server admin remove <did> [--actor <text>]
  open-campus-server trusted-verifier list
  open-campus-server trusted-verifier add <did> [--note <text>] [--actor <text>]
  open-campus-server trusted-verifier remove <did> [--actor <text>]
  open-campus-server invites issue [--did <did>] [--count <n>] [--ttl-days <days>] [--note <text>] [--actor <text>] [--json]
  open-campus-server invites list [--status active|used|revoked|expired|all] [--did <did>] [--limit <n>] [--json]
  open-campus-server invites revoke (--id <id> | --prefix <prefix> | --did <did>) [--reason <text>] [--actor <text>]";

fn subcommand_usage(subcmd: &str) -> String {
    let prefix = format!("  open-campus-server {subcmd} ");
    let mut lines = vec!["Usage:"];
    lines.extend(USAGE.lines().filter(|line| line.starts_with(&prefix)));
    lines.join("\n")
}

pub(crate) fn help_output(args: &[String]) -> Option<String> {
    if let Some(subcmd @ ("admin" | "trusted-verifier" | "invites")) =
        args.first().map(String::as_str)
    {
        let rest = &args[1..];
        if rest.is_empty() || rest.iter().any(|a| a == "-h" || a == "--help") {
            return Some(subcommand_usage(subcmd));
        }
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        return Some(USAGE.to_owned());
    }
    None
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        return run_cli(&args);
    }

    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("error: failed to start async runtime: {e}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(e) = rt.block_on(run_server()) {
        eprintln!("error: {e}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn run_server() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
                "open_campus_server=info,open_campus=info,tower_http=info".into()
            }),
        )
        .init();

    let mut cfg = Config::from_env();
    cfg.validate_security()?;
    if let Some(path) = std::env::var_os("OPEN_CAMPUS_FEEDS_FILE") {
        cfg.load_feed_rules(Path::new(&path))?;
    }
    let db = Db::open(&cfg.db_path)
        .map_err(|e| format!("open database {}: {e}", cfg.db_path.display()))?;
    let state = AppState::new(cfg.clone(), db);

    let app = xrpc::build_router(state.clone())
        .layer(security::build_cors_layer(&cfg))
        .layer(TraceLayer::new_for_http());

    let addr: SocketAddr = format!("{}:{}", cfg.host, cfg.port).parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    state.start_post_tagger();
    info!(
        "Open Campus XRPC server listening on http://{} (public_url={}, domain={})",
        listener.local_addr()?,
        cfg.public_url,
        cfg.domain
    );
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}

fn run_cli(args: &[String]) -> ExitCode {
    if let Some(usage) = help_output(args) {
        println!("{usage}");
        return ExitCode::SUCCESS;
    }

    let cmd = match cli::parse_cli(args) {
        Ok(cmd) => cmd,
        Err(msg) => {
            eprintln!("error: {msg}\n\n{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    let cfg = Config::from_env();
    let db = match Db::open(&cfg.db_path) {
        Ok(db) => db,
        Err(e) => {
            eprintln!("error: open database {}: {e}", cfg.db_path.display());
            return ExitCode::FAILURE;
        }
    };

    match cli::execute_cli(&db, &cfg, cmd) {
        Ok(output) => {
            print!("{output}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
