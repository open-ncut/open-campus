pub mod auth;
pub mod ui;

use crate::{db::Db, state::AppState};
use axum::Router;
use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde_json::json;

pub fn ui_routes(state: &AppState) -> Router<AppState> {
    auth::routes(state)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminEntry {
    pub did: String,
    pub handle: String,
    pub note: Option<String>,
    pub created_at: String,
    pub created_by: Option<String>,
}

pub fn is_admin(conn: &Connection, did: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM admins WHERE did = ?1)",
        params![did],
        |row| row.get(0),
    )
}

pub fn list_admins_conn(conn: &Connection) -> rusqlite::Result<Vec<AdminEntry>> {
    let mut stmt = conn.prepare(
        "SELECT a.did, COALESCE(u.handle, ''), a.note, a.created_at, a.created_by
         FROM admins a
         LEFT JOIN users u ON u.did = a.did
         ORDER BY a.created_at ASC, a.did ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(AdminEntry {
            did: row.get(0)?,
            handle: row.get(1)?,
            note: row.get(2)?,
            created_at: row.get(3)?,
            created_by: row.get(4)?,
        })
    })?;
    rows.collect()
}

pub fn list_admins(db: &Db) -> Result<Vec<AdminEntry>, String> {
    db.with_conn(list_admins_conn).map_err(|e| e.to_string())
}

pub fn add_admin(db: &Db, did: &str, note: Option<&str>, actor: &str) -> Result<String, String> {
    if actor.trim().is_empty() {
        return Err("actor must not be empty".into());
    }
    db.with_conn_mut(|conn| {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;

        let user: Option<(String, i64, String)> = tx
            .query_row(
                "SELECT handle, is_external, account_type FROM users WHERE did = ?1",
                params![did],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let Some((handle, is_external, account_type)) = user else {
            return Err(format!("user not found: {did}"));
        };
        if is_external != 0 || account_type != "active" {
            return Err(format!(
                "cannot add external or non-local user as admin: {did} ({handle})"
            ));
        }

        let now = Utc::now().to_rfc3339();
        tx.execute(
            "INSERT INTO admins (did, note, created_at, created_by)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(did) DO UPDATE SET
                 note = COALESCE(excluded.note, admins.note),
                 created_by = excluded.created_by",
            params![did, note, now, actor],
        )
        .map_err(|e| e.to_string())?;

        let details_json = json!({
            "note": note,
        })
        .to_string();
        tx.execute(
            "INSERT INTO moderation_audit_log (actor, action, target, report_id, details_json, created_at)
             VALUES (?1, 'admin-add', ?2, NULL, ?3, ?4)",
            params![actor, did, details_json, now],
        )
        .map_err(|e| e.to_string())?;

        tx.commit().map_err(|e| e.to_string())?;
        Ok(handle)
    })
}

pub fn remove_admin(db: &Db, did: &str, actor: &str) -> Result<(), String> {
    if actor.trim().is_empty() {
        return Err("actor must not be empty".into());
    }
    db.with_conn_mut(|conn| {
        let tx = conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| e.to_string())?;

        let deleted = tx
            .execute("DELETE FROM admins WHERE did = ?1", params![did])
            .map_err(|e| e.to_string())?;
        if deleted == 0 {
            return Err(format!("admin not found: {did}"));
        }

        let now = Utc::now().to_rfc3339();
        let details_json = json!({}).to_string();
        tx.execute(
            "INSERT INTO moderation_audit_log (actor, action, target, report_id, details_json, created_at)
             VALUES (?1, 'admin-remove', ?2, NULL, ?3, ?4)",
            params![actor, did, details_json, now],
        )
        .map_err(|e| e.to_string())?;

        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    })
}
