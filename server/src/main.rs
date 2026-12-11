use chrono::Utc;
use open_campus_server::{
    admin,
    config::Config,
    db::Db,
    invite::{
        self, AdminIssueOptions, AdminListFilter, AdminListStatus, AdminRevokeTarget,
        INVITE_TTL_DAYS, InviteStatus,
    },
    security,
    state::AppState,
    xrpc,
};
use rusqlite::{OptionalExtension, TransactionBehavior, params};
use serde_json::json;
use std::{net::SocketAddr, path::Path, process::ExitCode};
use tower_http::trace::TraceLayer;
use tracing::info;

const DEFAULT_ACTOR: &str = "script";
const USAGE: &str = "\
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

#[derive(Debug, PartialEq, Eq)]
enum CliCmd {
    Admin(AdminCmd),
    TrustedVerifier(TrustedVerifierCmd),
    Invites(InvitesCmd),
}

#[derive(Debug, PartialEq, Eq)]
enum AdminCmd {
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

#[derive(Debug, PartialEq, Eq)]
enum InvitesCmd {
    Issue {
        did: Option<String>,
        count: usize,
        ttl_days: i64,
        note: Option<String>,
        actor: String,
        json: bool,
    },
    List {
        status: AdminListStatus,
        did: Option<String>,
        limit: usize,
        json: bool,
    },
    Revoke {
        target: RevokeTargetArg,
        reason: Option<String>,
        actor: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum RevokeTargetArg {
    Id(String),
    Prefix(String),
    Did(String),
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

    let result = match cmd {
        CliCmd::Admin(sub) => run_admin(&db, sub),
        CliCmd::TrustedVerifier(sub) => run_trusted_verifier(&db, sub),
        CliCmd::Invites(sub) => run_invites(&db, &cfg, sub),
    };
    match result {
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

fn parse_cli(args: &[String]) -> Result<CliCmd, String> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err("missing subcommand".into());
    };
    let rest = &args[1..];
    match first {
        "admin" => parse_admin(rest).map(CliCmd::Admin),
        "trusted-verifier" => parse_trusted_verifier(rest).map(CliCmd::TrustedVerifier),
        "invites" => parse_invites(rest).map(CliCmd::Invites),
        other => Err(format!("unknown subcommand: {other}")),
    }
}

fn parse_admin(args: &[String]) -> Result<AdminCmd, String> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err("missing admin subcommand".into());
    };
    let rest = &args[1..];

    match action {
        "list" => {
            if let Some(extra) = rest.first() {
                return Err(format!("unexpected argument for list: {extra}"));
            }
            Ok(AdminCmd::List)
        }
        "add" => {
            let (did, note, actor) = parse_did_args(rest, true, "add")?;
            Ok(AdminCmd::Add { did, note, actor })
        }
        "remove" => {
            let (did, _, actor) = parse_did_args(rest, false, "remove")?;
            Ok(AdminCmd::Remove { did, actor })
        }
        other => Err(format!("unknown admin subcommand: {other}")),
    }
}

fn parse_trusted_verifier(args: &[String]) -> Result<TrustedVerifierCmd, String> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err("missing trusted-verifier subcommand".into());
    };
    let rest = &args[1..];

    match action {
        "list" => {
            if let Some(extra) = rest.first() {
                return Err(format!("unexpected argument for list: {extra}"));
            }
            Ok(TrustedVerifierCmd::List)
        }
        "add" => {
            let (did, note, actor) = parse_did_args(rest, true, "add")?;
            Ok(TrustedVerifierCmd::Add { did, note, actor })
        }
        "remove" => {
            let (did, _, actor) = parse_did_args(rest, false, "remove")?;
            Ok(TrustedVerifierCmd::Remove { did, actor })
        }
        other => Err(format!("unknown trusted-verifier subcommand: {other}")),
    }
}

fn take_flag_value(args: &[String], i: &mut usize, flag: &str) -> Result<Option<String>, String> {
    let arg = args[*i].as_str();
    if arg == flag {
        let val = args
            .get(*i + 1)
            .ok_or_else(|| format!("missing value for {flag}"))?;
        *i += 2;
        return Ok(Some(val.clone()));
    }
    if let Some(val) = arg.strip_prefix(flag).and_then(|s| s.strip_prefix('=')) {
        *i += 1;
        return Ok(Some(val.to_owned()));
    }
    Ok(None)
}

fn resolve_actor(actor: Option<String>) -> Result<String, String> {
    match actor {
        Some(a) if a.trim().is_empty() => Err("--actor must not be empty".into()),
        Some(a) => Ok(a),
        None => Ok(DEFAULT_ACTOR.to_owned()),
    }
}

fn parse_invites(args: &[String]) -> Result<InvitesCmd, String> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err("missing invites subcommand".into());
    };
    let rest = &args[1..];
    match action {
        "issue" => parse_invites_issue(rest),
        "list" => parse_invites_list(rest),
        "revoke" => parse_invites_revoke(rest),
        other => Err(format!("unknown invites subcommand: {other}")),
    }
}

fn parse_invites_issue(args: &[String]) -> Result<InvitesCmd, String> {
    let mut did: Option<String> = None;
    let mut count: usize = 1;
    let mut ttl_days: i64 = INVITE_TTL_DAYS;
    let mut note: Option<String> = None;
    let mut actor: Option<String> = None;
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(val) = take_flag_value(args, &mut i, "--did")? {
            did = Some(val);
        } else if let Some(val) = take_flag_value(args, &mut i, "--count")? {
            count = val
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("invalid integer for --count: {val}"))?;
        } else if let Some(val) = take_flag_value(args, &mut i, "--ttl-days")? {
            ttl_days = val
                .trim()
                .parse::<i64>()
                .map_err(|_| format!("invalid integer for --ttl-days: {val}"))?;
        } else if let Some(val) = take_flag_value(args, &mut i, "--note")? {
            note = Some(val);
        } else if let Some(val) = take_flag_value(args, &mut i, "--actor")? {
            actor = Some(val);
        } else if arg == "--json" {
            json = true;
            i += 1;
        } else if arg.starts_with('-') {
            return Err(format!("unknown option: {arg}"));
        } else {
            return Err(format!("unexpected argument: {arg}"));
        }
    }

    Ok(InvitesCmd::Issue {
        did,
        count,
        ttl_days,
        note,
        actor: resolve_actor(actor)?,
        json,
    })
}

fn parse_invites_list(args: &[String]) -> Result<InvitesCmd, String> {
    let mut status = AdminListStatus::All;
    let mut did: Option<String> = None;
    let mut limit: usize = 50;
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(val) = take_flag_value(args, &mut i, "--status")? {
            status = AdminListStatus::parse(&val)?;
        } else if let Some(val) = take_flag_value(args, &mut i, "--did")? {
            did = Some(val);
        } else if let Some(val) = take_flag_value(args, &mut i, "--limit")? {
            limit = val
                .trim()
                .parse::<usize>()
                .map_err(|_| format!("invalid integer for --limit: {val}"))?;
        } else if arg == "--json" {
            json = true;
            i += 1;
        } else if arg.starts_with('-') {
            return Err(format!("unknown option: {arg}"));
        } else {
            return Err(format!("unexpected argument: {arg}"));
        }
    }

    Ok(InvitesCmd::List {
        status,
        did,
        limit,
        json,
    })
}

fn parse_invites_revoke(args: &[String]) -> Result<InvitesCmd, String> {
    let mut id: Option<String> = None;
    let mut prefix: Option<String> = None;
    let mut did: Option<String> = None;
    let mut reason: Option<String> = None;
    let mut actor: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if let Some(val) = take_flag_value(args, &mut i, "--id")? {
            id = Some(val);
        } else if let Some(val) = take_flag_value(args, &mut i, "--prefix")? {
            prefix = Some(val);
        } else if let Some(val) = take_flag_value(args, &mut i, "--did")? {
            did = Some(val);
        } else if let Some(val) = take_flag_value(args, &mut i, "--reason")? {
            reason = Some(val);
        } else if let Some(val) = take_flag_value(args, &mut i, "--actor")? {
            actor = Some(val);
        } else if arg.starts_with('-') {
            return Err(format!("unknown option: {arg}"));
        } else {
            return Err(format!("unexpected argument: {arg}"));
        }
    }

    let targets: Vec<RevokeTargetArg> = [
        id.map(RevokeTargetArg::Id),
        prefix.map(RevokeTargetArg::Prefix),
        did.map(RevokeTargetArg::Did),
    ]
    .into_iter()
    .flatten()
    .collect();
    if targets.len() != 1 {
        return Err("specify exactly one of --id, --prefix, or --did".into());
    }
    let target = targets.into_iter().next().expect("checked len == 1");

    Ok(InvitesCmd::Revoke {
        target,
        reason,
        actor: resolve_actor(actor)?,
    })
}

fn parse_did_args(
    args: &[String],
    allow_note: bool,
    action: &str,
) -> Result<(String, Option<String>, String), String> {
    let mut did: Option<String> = None;
    let mut note: Option<String> = None;
    let mut actor: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if allow_note && arg == "--note" {
            let val = args
                .get(i + 1)
                .ok_or_else(|| "missing value for --note".to_string())?;
            note = Some(val.clone());
            i += 2;
        } else if allow_note && let Some(val) = arg.strip_prefix("--note=") {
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
        .ok_or_else(|| format!("missing <did> for {action}"))?;
    let actor = match actor {
        Some(a) if a.trim().is_empty() => return Err("--actor must not be empty".into()),
        Some(a) => a,
        None => DEFAULT_ACTOR.to_owned(),
    };

    Ok((did, note, actor))
}

fn sanitize_tsv(value: &str) -> String {
    value.replace(['\t', '\r', '\n'], " ")
}

fn run_admin(db: &Db, cmd: AdminCmd) -> Result<String, String> {
    match cmd {
        AdminCmd::List => {
            let rows = admin::list_admins(db)?;
            let mut out = String::from("did\thandle\tnote\tcreated_at\tcreated_by\n");
            for row in rows {
                let note = sanitize_tsv(row.note.as_deref().unwrap_or(""));
                let created_by = sanitize_tsv(row.created_by.as_deref().unwrap_or(""));
                out.push_str(&format!(
                    "{}\t{}\t{}\t{}\t{}\n",
                    row.did, row.handle, note, row.created_at, created_by
                ));
            }
            Ok(out)
        }
        AdminCmd::Add { did, note, actor } => {
            let handle = admin::add_admin(db, &did, note.as_deref(), &actor)?;
            Ok(format!("Added admin: {did} ({handle})\n"))
        }
        AdminCmd::Remove { did, actor } => {
            admin::remove_admin(db, &did, &actor)?;
            Ok(format!("Removed admin: {did}\n"))
        }
    }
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

fn format_invite_status(status: InviteStatus) -> &'static str {
    match status {
        InviteStatus::Active => "active",
        InviteStatus::Used => "used",
        InviteStatus::Revoked => "revoked",
        InviteStatus::Expired => "expired",
    }
}

fn format_invite_origin(origin: invite::InviteOrigin) -> &'static str {
    match origin {
        invite::InviteOrigin::User => "user",
        invite::InviteOrigin::Admin => "admin",
    }
}

fn run_invites(db: &Db, cfg: &Config, cmd: InvitesCmd) -> Result<String, String> {
    match cmd {
        InvitesCmd::Issue {
            did,
            count,
            ttl_days,
            note,
            actor,
            json,
        } => {
            cfg.validate_security()?;
            let result = invite::admin_issue(
                db,
                cfg,
                AdminIssueOptions {
                    did,
                    count,
                    ttl_days,
                    note,
                    actor,
                },
            )?;
            if json {
                let text = serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?;
                return Ok(format!("{text}\n"));
            }
            let mut out = format!(
                "Issued {} invite(s) for period {} (expires {}):\n",
                result.codes.len(),
                result.period,
                result.expires_at
            );
            for item in result.codes {
                out.push_str(&format!("{}\t{}\n", item.id, item.code));
            }
            Ok(out)
        }
        InvitesCmd::List {
            status,
            did,
            limit,
            json,
        } => {
            let rows = invite::admin_list(db, AdminListFilter { status, did, limit })?;
            if json {
                let text = serde_json::to_string_pretty(&rows).map_err(|e| e.to_string())?;
                return Ok(format!("{text}\n"));
            }
            let mut out = String::from(
                "id\tprefix\tstatus\torigin\tinviter_did\tperiod\texpires_at\tused_by_did\trevoked_by\trevoke_reason\tnote\n",
            );
            for row in rows {
                let inviter = sanitize_tsv(row.inviter_did.as_deref().unwrap_or(""));
                let used_by = sanitize_tsv(row.used_by_did.as_deref().unwrap_or(""));
                let revoked_by = sanitize_tsv(row.revoked_by.as_deref().unwrap_or(""));
                let reason = sanitize_tsv(row.revoke_reason.as_deref().unwrap_or(""));
                let note = sanitize_tsv(row.note.as_deref().unwrap_or(""));
                out.push_str(&format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
                    row.id,
                    row.prefix,
                    format_invite_status(row.status),
                    format_invite_origin(row.origin),
                    inviter,
                    row.period,
                    row.expires_at,
                    used_by,
                    revoked_by,
                    reason,
                    note
                ));
            }
            Ok(out)
        }
        InvitesCmd::Revoke {
            target,
            reason,
            actor,
        } => {
            let mapped = match target {
                RevokeTargetArg::Id(id) => AdminRevokeTarget::ById(id),
                RevokeTargetArg::Prefix(prefix) => AdminRevokeTarget::ByPrefix(prefix),
                RevokeTargetArg::Did(did) => AdminRevokeTarget::ByDid(did),
            };
            let revoked = invite::admin_revoke(db, mapped, reason, &actor)?;
            Ok(format!("Revoked {revoked} invite code(s)\n"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn parses_admin_cli() {
        assert_eq!(
            parse_cli(&args(&["admin", "list"])).unwrap(),
            CliCmd::Admin(AdminCmd::List)
        );
        assert_eq!(
            parse_cli(&args(&[
                "admin",
                "add",
                "did:plc:alice",
                "--note",
                "ops lead",
                "--actor=script:alice"
            ]))
            .unwrap(),
            CliCmd::Admin(AdminCmd::Add {
                did: "did:plc:alice".into(),
                note: Some("ops lead".into()),
                actor: "script:alice".into(),
            })
        );
        assert_eq!(
            parse_cli(&args(&["admin", "remove", "did:plc:alice"])).unwrap(),
            CliCmd::Admin(AdminCmd::Remove {
                did: "did:plc:alice".into(),
                actor: "script".into(),
            })
        );
        assert!(parse_cli(&args(&["admin"])).is_err());
        assert!(parse_cli(&args(&["admin", "list", "extra"])).is_err());
        assert!(parse_cli(&args(&["admin", "add"])).is_err());
        assert!(parse_cli(&args(&["admin", "remove", "did:plc:a", "--note", "x"])).is_err());
    }

    #[test]
    fn parses_invites_issue_and_revoke_cli() {
        assert_eq!(
            parse_cli(&args(&[
                "invites",
                "issue",
                "--count",
                "3",
                "--ttl-days=14",
                "--note",
                "fall batch",
                "--json"
            ]))
            .unwrap(),
            CliCmd::Invites(InvitesCmd::Issue {
                did: None,
                count: 3,
                ttl_days: 14,
                note: Some("fall batch".into()),
                actor: "script".into(),
                json: true,
            })
        );
        assert_eq!(
            parse_cli(&args(&[
                "invites", "revoke", "--prefix", "OC-ABCD", "--reason", "test"
            ]))
            .unwrap(),
            CliCmd::Invites(InvitesCmd::Revoke {
                target: RevokeTargetArg::Prefix("OC-ABCD".into()),
                reason: Some("test".into()),
                actor: "script".into(),
            })
        );
        assert!(parse_cli(&args(&["invites", "revoke", "--id", "1", "--did", "did:x"])).is_err());
        assert!(parse_cli(&args(&["invites", "revoke"])).is_err());
    }
}
