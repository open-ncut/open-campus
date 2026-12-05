use chrono::Utc;
use open_campus_server::{config::Config, db::Db, security, state::AppState, xrpc};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::json;
use std::{net::SocketAddr, path::Path, process::ExitCode};
use tower_http::trace::TraceLayer;
use tracing::info;

const DEFAULT_ACTOR: &str = "script";
const USAGE: &str = "\
Usage:
  open-campus-server
  open-campus-server trusted-verifier list
  open-campus-server trusted-verifier add <did> [--note <text>] [--actor <text>]
  open-campus-server trusted-verifier remove <did> [--actor <text>]";

#[derive(Debug, PartialEq, Eq)]
enum TrustedVerifierCmd {
    List,
    Add {
        did: String,
        note: Option<String>,
        actor: String,
    },
    Remove {
        did: String,
        actor: String,
    },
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
    db.migrate_legacy_identities(&cfg);
    let state = AppState::new(cfg.clone(), db);

    let app = xrpc::build_router(state)
        .layer(security::build_cors_layer(&cfg))
        .layer(TraceLayer::new_for_http());

    let addr: SocketAddr = format!("{}:{}", cfg.host, cfg.port).parse()?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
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
    let cmd = match parse_cli(args) {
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

    match run_trusted_verifier(&db, cmd) {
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

fn parse_cli(args: &[String]) -> Result<TrustedVerifierCmd, String> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err("missing subcommand".into());
    };
    if first != "trusted-verifier" {
        return Err(format!("unknown subcommand: {first}"));
    }

    let Some(action) = args.get(1).map(String::as_str) else {
        return Err("missing trusted-verifier subcommand".into());
    };
    let rest = &args[2..];

    match action {
        "list" => {
            if let Some(extra) = rest.first() {
                return Err(format!("unexpected argument for list: {extra}"));
            }
            Ok(TrustedVerifierCmd::List)
        }
        "add" => parse_add(rest),
        "remove" => parse_remove(rest),
        other => Err(format!("unknown trusted-verifier subcommand: {other}")),
    }
}

fn parse_add(args: &[String]) -> Result<TrustedVerifierCmd, String> {
    let mut did: Option<String> = None;
    let mut note: Option<String> = None;
    let mut actor: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--note" {
            let val = args
                .get(i + 1)
                .ok_or_else(|| "missing value for --note".to_string())?;
            note = Some(val.clone());
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--note=") {
            note = Some(val.to_owned());
            i += 1;
        } else if arg == "--actor" {
            let val = args
                .get(i + 1)
                .ok_or_else(|| "missing value for --actor".to_string())?;
            actor = Some(val.clone());
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--actor=") {
            actor = Some(val.to_owned());
            i += 1;
        } else if arg.starts_with('-') {
            return Err(format!("unknown option: {arg}"));
        } else if did.is_none() {
            did = Some(arg.to_owned());
            i += 1;
        } else {
            return Err(format!("unexpected argument: {arg}"));
        }
    }

    let did = did
        .filter(|d| !d.trim().is_empty())
        .ok_or_else(|| "missing <did> for add".to_string())?;
    let actor = match actor {
        Some(a) if a.trim().is_empty() => return Err("--actor must not be empty".into()),
        Some(a) => a,
        None => DEFAULT_ACTOR.to_owned(),
    };

    Ok(TrustedVerifierCmd::Add { did, note, actor })
}

fn parse_remove(args: &[String]) -> Result<TrustedVerifierCmd, String> {
    let mut did: Option<String> = None;
    let mut actor: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--actor" {
            let val = args
                .get(i + 1)
                .ok_or_else(|| "missing value for --actor".to_string())?;
            actor = Some(val.clone());
            i += 2;
        } else if let Some(val) = arg.strip_prefix("--actor=") {
            actor = Some(val.to_owned());
            i += 1;
        } else if arg.starts_with('-') {
            return Err(format!("unknown option: {arg}"));
        } else if did.is_none() {
            did = Some(arg.to_owned());
            i += 1;
        } else {
            return Err(format!("unexpected argument: {arg}"));
        }
    }

    let did = did
        .filter(|d| !d.trim().is_empty())
        .ok_or_else(|| "missing <did> for remove".to_string())?;
    let actor = match actor {
        Some(a) if a.trim().is_empty() => return Err("--actor must not be empty".into()),
        Some(a) => a,
        None => DEFAULT_ACTOR.to_owned(),
    };

    Ok(TrustedVerifierCmd::Remove { did, actor })
}

fn sanitize_tsv(value: &str) -> String {
    value.replace(['\t', '\r', '\n'], " ")
}

fn run_trusted_verifier(db: &Db, cmd: TrustedVerifierCmd) -> Result<String, String> {
    match cmd {
        TrustedVerifierCmd::List => db.with_conn(|conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT tv.did, COALESCE(u.handle, ''), tv.note, tv.created_at, tv.created_by
                     FROM trusted_verifiers tv
                     LEFT JOIN users u ON u.did = tv.did
                     ORDER BY tv.created_at ASC, tv.did ASC",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<String>>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ))
                })
                .map_err(|e| e.to_string())?;

            let mut out = String::from("did\thandle\tnote\tcreated_at\tcreated_by\n");
            for row in rows {
                let (did, handle, note, created_at, created_by) = row.map_err(|e| e.to_string())?;
                let note = sanitize_tsv(note.as_deref().unwrap_or(""));
                let created_by = sanitize_tsv(created_by.as_deref().unwrap_or(""));
                out.push_str(&format!(
                    "{did}\t{handle}\t{note}\t{created_at}\t{created_by}\n"
                ));
            }
            Ok(out)
        }),
        TrustedVerifierCmd::Add { did, note, actor } => db.with_conn_mut(|conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|e| e.to_string())?;

            let user: Option<(String, i64)> = tx
                .query_row(
                    "SELECT handle, is_external FROM users WHERE did = ?1",
                    params![did],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;

            let Some((handle, is_external)) = user else {
                return Err(format!("user not found: {did}"));
            };
            if is_external != 0 {
                return Err(format!(
                    "cannot add external user as trusted verifier: {did} ({handle})"
                ));
            }

            let now = Utc::now().to_rfc3339();
            tx.execute(
                "INSERT INTO trusted_verifiers (did, note, created_at, created_by)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(did) DO UPDATE SET
                     note = COALESCE(excluded.note, trusted_verifiers.note),
                     created_by = excluded.created_by",
                params![did, note, now, actor],
            )
            .map_err(|e| e.to_string())?;

            let details_json = json!({
                "actor": actor,
                "note": note,
            })
            .to_string();
            tx.execute(
                "INSERT INTO verification_audit_log (action, issuer_did, subject_did, uri, app_password_id, details_json, created_at)
                 VALUES ('trusted-verifier-add', ?1, NULL, NULL, NULL, ?2, ?3)",
                params![did, details_json, now],
            )
            .map_err(|e| e.to_string())?;

            tx.commit().map_err(|e| e.to_string())?;
            Ok(format!("Added trusted verifier: {did} ({handle})\n"))
        }),
        TrustedVerifierCmd::Remove { did, actor } => db.with_conn_mut(|conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|e| e.to_string())?;

            let deleted = tx
                .execute("DELETE FROM trusted_verifiers WHERE did = ?1", params![did])
                .map_err(|e| e.to_string())?;
            if deleted == 0 {
                return Err(format!("trusted verifier not found: {did}"));
            }

            let now = Utc::now().to_rfc3339();
            let details_json = json!({
                "actor": actor,
            })
            .to_string();
            tx.execute(
                "INSERT INTO verification_audit_log (action, issuer_did, subject_did, uri, app_password_id, details_json, created_at)
                 VALUES ('trusted-verifier-remove', ?1, NULL, NULL, NULL, ?2, ?3)",
                params![did, details_json, now],
            )
            .map_err(|e| e.to_string())?;

            tx.commit().map_err(|e| e.to_string())?;
            Ok(format!("Removed trusted verifier: {did}\n"))
        }),
    }
}
