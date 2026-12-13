use super::Claims;
use chrono::{Duration, Utc};
use std::collections::HashMap;
use std::sync::{OnceLock, RwLock};

static REVOKED_JTIS: OnceLock<RwLock<HashMap<String, usize>>> = OnceLock::new();

fn revoked_jtis() -> &'static RwLock<HashMap<String, usize>> {
    REVOKED_JTIS.get_or_init(|| RwLock::new(HashMap::new()))
}

pub fn load_revoked_tokens(conn: &rusqlite::Connection) {
    let now = Utc::now().timestamp().max(0) as usize;
    let _ = conn.execute(
        "DELETE FROM revoked_tokens WHERE exp <= ?1",
        rusqlite::params![now as i64],
    );
    let Ok(mut stmt) = conn.prepare("SELECT jti, exp FROM revoked_tokens WHERE exp > ?1") else {
        return;
    };
    let Ok(rows) = stmt.query_map(rusqlite::params![now as i64], |r| {
        let jti: String = r.get(0)?;
        let exp: i64 = r.get(1)?;
        Ok((jti, exp.max(0) as usize))
    }) else {
        return;
    };
    if let Ok(mut map) = revoked_jtis().write() {
        for (jti, exp) in rows.flatten() {
            map.insert(jti, exp);
        }
    }
}

fn sid_revocation_key(sid: &str) -> String {
    format!("sid:{sid}")
}

fn persist_revocations(db: &crate::db::Db, entries: &[(&str, usize)], now: usize) {
    db.with_conn(|conn| {
        let _ = conn.execute(
            "DELETE FROM revoked_tokens WHERE exp <= ?1",
            rusqlite::params![now as i64],
        );
        for (key, exp) in entries {
            let _ = conn.execute(
                "INSERT OR REPLACE INTO revoked_tokens (jti, exp) VALUES (?1, ?2)",
                rusqlite::params![key, *exp as i64],
            );
        }
    });
}

pub fn try_revoke_jti(db: &crate::db::Db, claims: &Claims) -> bool {
    if claims.jti.is_empty() {
        return false;
    }
    let now = Utc::now().timestamp().max(0) as usize;
    let newly_revoked = if let Ok(mut map) = revoked_jtis().write() {
        if map.len() > 256 {
            map.retain(|_, exp| *exp > now);
        }
        if map.contains_key(&claims.jti)
            || (!claims.sid.is_empty() && map.contains_key(&sid_revocation_key(&claims.sid)))
        {
            false
        } else {
            map.insert(claims.jti.clone(), claims.exp);
            true
        }
    } else {
        return false;
    };

    if newly_revoked {
        persist_revocations(db, &[(&claims.jti, claims.exp)], now);
    }
    newly_revoked
}

pub fn revoke_session(db: &crate::db::Db, claims: &Claims) {
    let now = Utc::now().timestamp().max(0) as usize;
    let sid_exp = claims
        .exp
        .max((Utc::now() + Duration::days(30)).timestamp().max(0) as usize);
    let sid_key = (!claims.sid.is_empty()).then(|| sid_revocation_key(&claims.sid));

    if let Ok(mut map) = revoked_jtis().write() {
        if map.len() > 256 {
            map.retain(|_, exp| *exp > now);
        }
        if !claims.jti.is_empty() {
            map.insert(claims.jti.clone(), claims.exp);
        }
        if let Some(ref key) = sid_key {
            map.insert(key.clone(), sid_exp);
        }
    }

    let mut entries: Vec<(&str, usize)> = Vec::with_capacity(2);
    if !claims.jti.is_empty() {
        entries.push((&claims.jti, claims.exp));
    }
    if let Some(ref key) = sid_key {
        entries.push((key.as_str(), sid_exp));
    }
    if !entries.is_empty() {
        persist_revocations(db, &entries, now);
    }
}

pub(super) fn is_claims_revoked(claims: &Claims) -> bool {
    let Ok(map) = revoked_jtis().read() else {
        return false;
    };
    if !claims.jti.is_empty() && map.contains_key(&claims.jti) {
        return true;
    }
    if !claims.sid.is_empty() && map.contains_key(&sid_revocation_key(&claims.sid)) {
        return true;
    }
    false
}
