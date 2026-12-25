use super::{AdminCmd, CliCmd, InvitesCmd, LabelerCmd, RevokeTargetArg, TrustedVerifierCmd};
use chrono::Utc;
use open_campus_server::{
    account_state::ensure_active_local_user_handle,
    admin,
    config::Config,
    db::Db,
    invite::{self, AdminIssueOptions, AdminListFilter, AdminRevokeTarget, InviteStatus},
    labels,
};
use rusqlite::{TransactionBehavior, params};
use serde_json::json;

pub(crate) fn execute_cli(db: &Db, cfg: &Config, cmd: CliCmd) -> Result<String, String> {
    match cmd {
        CliCmd::Admin(sub) => run_admin(db, sub),
        CliCmd::TrustedVerifier(sub) => run_trusted_verifier(db, sub),
        CliCmd::Labeler(sub) => run_labeler(db, sub),
        CliCmd::Invites(sub) => run_invites(db, cfg, sub),
    }
}

fn run_labeler(db: &Db, cmd: LabelerCmd) -> Result<String, String> {
    match cmd {
        LabelerCmd::List => {
            let rows = labels::list_trusted_labelers(db)?;
            let mut out = String::from("did\thandle\tactive\tnote\tcreated_at\tcreated_by\n");
            for row in rows {
                let note = sanitize_tsv(row.note.as_deref().unwrap_or(""));
                let created_by = sanitize_tsv(row.created_by.as_deref().unwrap_or(""));
                out.push_str(&format!(
                    "{}\t{}\t{}\t{}\t{}\t{}\n",
                    row.did, row.handle, row.has_service_record, note, row.created_at, created_by
                ));
            }
            Ok(out)
        }
        LabelerCmd::Add { did, note, actor } => {
            let handle = labels::add_trusted_labeler(db, &did, note.as_deref(), &actor)?;
            Ok(format!("Added trusted labeler: {did} ({handle})\n"))
        }
        LabelerCmd::Remove { did, actor } => {
            labels::remove_trusted_labeler(db, &did, &actor)?;
            Ok(format!("Removed trusted labeler: {did}\n"))
        }
    }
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

pub(super) fn run_trusted_verifier(db: &Db, cmd: TrustedVerifierCmd) -> Result<String, String> {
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

            let handle = ensure_active_local_user_handle(&tx, &did, "trusted verifier")?;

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
