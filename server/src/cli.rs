mod exec;

pub(crate) use exec::execute_cli;

use open_campus_server::invite::{AdminListStatus, INVITE_TTL_DAYS};

const DEFAULT_ACTOR: &str = "script";

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CliCmd {
    Admin(AdminCmd),
    TrustedVerifier(TrustedVerifierCmd),
    Labeler(LabelerCmd),
    Invites(InvitesCmd),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AdminCmd {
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
pub(crate) enum TrustedVerifierCmd {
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
pub(crate) enum LabelerCmd {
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
pub(crate) enum InvitesCmd {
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
pub(crate) enum RevokeTargetArg {
    Id(String),
    Prefix(String),
    Did(String),
}

pub(crate) fn parse_cli(args: &[String]) -> Result<CliCmd, String> {
    let Some(first) = args.first().map(String::as_str) else {
        return Err("missing subcommand".into());
    };
    let rest = &args[1..];
    match first {
        "admin" => parse_admin(rest).map(CliCmd::Admin),
        "trusted-verifier" => parse_trusted_verifier(rest).map(CliCmd::TrustedVerifier),
        "labeler" => parse_labeler(rest).map(CliCmd::Labeler),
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

fn parse_labeler(args: &[String]) -> Result<LabelerCmd, String> {
    let Some(action) = args.first().map(String::as_str) else {
        return Err("missing labeler subcommand".into());
    };
    let rest = &args[1..];

    match action {
        "list" => {
            if let Some(extra) = rest.first() {
                return Err(format!("unexpected argument for list: {extra}"));
            }
            Ok(LabelerCmd::List)
        }
        "add" => {
            let (did, note, actor) = parse_did_args(rest, true, "add")?;
            Ok(LabelerCmd::Add { did, note, actor })
        }
        "remove" => {
            let (did, _, actor) = parse_did_args(rest, false, "remove")?;
            Ok(LabelerCmd::Remove { did, actor })
        }
        other => Err(format!("unknown labeler subcommand: {other}")),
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
    let actor = resolve_actor(actor)?;

    Ok((did, note, actor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{USAGE, help_output};
    use open_campus_server::db::Db;
    use rusqlite::params;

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

    #[test]
    fn help_output_handles_top_level_and_subcommands() {
        assert_eq!(help_output(&args(&["--help"])).as_deref(), Some(USAGE));
        assert_eq!(help_output(&args(&["-h"])).as_deref(), Some(USAGE));

        for sub in ["admin", "trusted-verifier", "invites"] {
            let zero_arg = help_output(&args(&[sub])).expect("subcommand zero-arg help");
            assert!(zero_arg.starts_with("Usage:\n"));
            assert!(zero_arg.contains(&format!("open-campus-server {sub} ")));
            for other in ["admin", "trusted-verifier", "invites"] {
                if other != sub {
                    assert!(!zero_arg.contains(&format!("open-campus-server {other} ")));
                }
            }
            assert_eq!(help_output(&args(&[sub, "--help"])), Some(zero_arg.clone()));
            assert_eq!(help_output(&args(&[sub, "-h"])), Some(zero_arg));
        }

        assert_eq!(help_output(&args(&["admin", "list"])), None);
    }

    #[test]
    fn trusted_verifier_add_requires_active_local_user() {
        let db = Db::open_in_memory().unwrap();
        db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO users (did, handle, is_external, account_type, lifecycle_state, created_at)
                 VALUES
                   ('did:plc:active', 'alice.test', 0, 'active', 'active', '2026-01-01T00:00:00Z'),
                   ('did:plc:deact', 'deact.test', 0, 'active', 'deactivated', '2026-01-01T00:00:00Z'),
                   ('did:plc:shadow', 'shadow.test', 0, 'shadow', 'shadow', '2026-01-01T00:00:00Z'),
                   ('did:plc:ext', 'ext.test', 1, 'active', 'active', '2026-01-01T00:00:00Z')",
                params![],
            )
            .unwrap();
        });

        let ok = exec::run_trusted_verifier(
            &db,
            TrustedVerifierCmd::Add {
                did: "did:plc:active".into(),
                note: None,
                actor: "script".into(),
            },
        );
        assert!(ok.is_ok());

        for bad_did in ["did:plc:deact", "did:plc:shadow", "did:plc:ext"] {
            let err = exec::run_trusted_verifier(
                &db,
                TrustedVerifierCmd::Add {
                    did: bad_did.into(),
                    note: None,
                    actor: "script".into(),
                },
            )
            .unwrap_err();
            assert!(err.contains("cannot add external or non-local user"));
        }
    }
}
