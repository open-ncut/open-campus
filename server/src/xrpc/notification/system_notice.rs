use crate::{
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    Json,
    extract::{State, rejection::JsonRejection},
};
use chrono::Utc;
use rusqlite::{TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use uuid::Uuid;

pub(super) const SYSTEM_NOTICE_REASON: &str = "system-notice";
pub(super) const SYSTEM_NOTICE_RECORD_TYPE: &str = "open.campus.notification.systemNotice";
const MAX_TITLE_CHARS: usize = 120;
const MAX_BODY_CHARS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum SystemNoticeLevel {
    Info,
    Warning,
}

impl SystemNoticeLevel {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
        }
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw {
            "info" => Some(Self::Info),
            "warning" => Some(Self::Warning),
            _ => None,
        }
    }
}

#[derive(Debug, Deserialize)]
pub(crate) struct SystemNoticeRequest {
    pub(crate) title: String,
    pub(crate) body: String,
    pub(crate) level: String,
    #[serde(default)]
    pub(crate) url: Option<String>,
    #[serde(default)]
    pub(crate) recipients: Option<Vec<String>>,
}

#[derive(Debug, Serialize)]
struct StoredSystemNotice<'a> {
    #[serde(rename = "$type")]
    record_type: &'static str,
    title: &'a str,
    body: &'a str,
    level: SystemNoticeLevel,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<&'a str>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct ParsedSystemNotice {
    pub(super) title: String,
    pub(super) body: String,
    pub(super) level: SystemNoticeLevel,
    pub(super) url: Option<String>,
}

#[derive(Deserialize)]
struct RawSystemNoticeRecord {
    #[serde(rename = "$type")]
    record_type: Option<String>,
    title: String,
    body: String,
    level: SystemNoticeLevel,
    #[serde(default)]
    url: Option<String>,
}

enum TargetRecipients {
    AllActive,
    Explicit(Vec<String>),
}

struct ValidatedSystemNotice {
    title: String,
    body: String,
    level: SystemNoticeLevel,
    url: Option<String>,
    recipients: TargetRecipients,
}

fn validate_https_url(raw: &str) -> XrpcResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return Err(XrpcError::bad_request("URL must be a valid https:// URL"));
    }
    let parsed = url::Url::parse(trimmed)
        .map_err(|_| XrpcError::bad_request("URL must be a valid https:// URL"))?;
    let has_raw_userinfo = trimmed
        .split_once("://")
        .and_then(|(_, rest)| rest.split(['/', '\\', '?', '#']).next())
        .is_some_and(|authority| authority.contains('@'));
    if parsed.scheme() != "https"
        || parsed.host_str().is_none_or(str::is_empty)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || has_raw_userinfo
    {
        return Err(XrpcError::bad_request(
            "URL must use https:// with a valid host",
        ));
    }
    Ok(trimmed.to_owned())
}

fn validate_request(input: SystemNoticeRequest) -> XrpcResult<ValidatedSystemNotice> {
    let title = input.title.trim();
    let title_len = title.chars().count();
    if !(1..=MAX_TITLE_CHARS).contains(&title_len) {
        return Err(XrpcError::bad_request(format!(
            "Title must be between 1 and {MAX_TITLE_CHARS} characters"
        )));
    }

    let body = input.body.trim();
    let body_len = body.chars().count();
    if !(1..=MAX_BODY_CHARS).contains(&body_len) {
        return Err(XrpcError::bad_request(format!(
            "Body must be between 1 and {MAX_BODY_CHARS} characters"
        )));
    }

    let level = SystemNoticeLevel::parse(&input.level)
        .ok_or_else(|| XrpcError::bad_request("Level must be 'info' or 'warning'"))?;

    let url = input.url.as_deref().map(validate_https_url).transpose()?;

    let recipients = match input.recipients {
        None => TargetRecipients::AllActive,
        Some(list) => {
            if list.is_empty() {
                return Err(XrpcError::bad_request(
                    "Recipients must not be empty; omit recipients to target all active users",
                ));
            }
            let mut seen = HashSet::with_capacity(list.len());
            let mut deduped = Vec::with_capacity(list.len());
            for raw_did in list {
                let did = raw_did.trim();
                if did.is_empty() {
                    return Err(XrpcError::bad_request("Recipient DID must not be empty"));
                }
                if seen.insert(did.to_owned()) {
                    deduped.push(did.to_owned());
                }
            }
            TargetRecipients::Explicit(deduped)
        }
    };

    Ok(ValidatedSystemNotice {
        title: title.to_owned(),
        body: body.to_owned(),
        level,
        url,
        recipients,
    })
}

pub(super) fn parse_record(value: &Value) -> Option<ParsedSystemNotice> {
    let raw: RawSystemNoticeRecord = serde_json::from_value(value.clone()).ok()?;
    if raw
        .record_type
        .as_deref()
        .is_some_and(|kind| kind != SYSTEM_NOTICE_RECORD_TYPE)
    {
        return None;
    }
    let title = raw.title.trim();
    let body = raw.body.trim();
    if title.is_empty() || body.is_empty() {
        return None;
    }
    let url = raw
        .url
        .as_deref()
        .and_then(|raw_url| validate_https_url(raw_url).ok());
    Some(ParsedSystemNotice {
        title: title.to_owned(),
        body: body.to_owned(),
        level: raw.level,
        url,
    })
}

pub(crate) async fn dispatch_system_notice(
    state: &AppState,
    input: SystemNoticeRequest,
    audit_actor: &str,
) -> XrpcResult<usize> {
    let validated = validate_request(input)?;

    let stored = StoredSystemNotice {
        record_type: SYSTEM_NOTICE_RECORD_TYPE,
        title: &validated.title,
        body: &validated.body,
        level: validated.level,
        url: validated.url.as_deref(),
    };
    let record_json =
        serde_json::to_string(&stored).map_err(|err| XrpcError::internal(err.to_string()))?;

    let notice_id = Uuid::new_v4();
    let record_uri = format!(
        "at://{}/{SYSTEM_NOTICE_RECORD_TYPE}/{notice_id}",
        state.config.service_did
    );
    let record_cid = crate::core::cid::cid_from_bytes(record_json.as_bytes());
    let author_did = state.config.system_notice_author_did.clone();
    let now = Utc::now().to_rfc3339();
    let target = validated.recipients;
    let audit_actor = audit_actor.to_owned();
    let audit_title = validated.title;
    let audit_level = validated.level.as_str();

    state
        .db
        .write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let is_all = matches!(target, TargetRecipients::AllActive);
            let recipients = match target {
                TargetRecipients::AllActive => {
                    let mut stmt = tx.prepare(
                        "SELECT did FROM users
                         WHERE account_type = 'active' AND lifecycle_state = 'active'
                         ORDER BY did",
                    )?;
                    stmt.query_map([], |row| row.get::<_, String>(0))?
                        .collect::<rusqlite::Result<Vec<_>>>()?
                }
                TargetRecipients::Explicit(requested) => {
                    let mut check = tx.prepare(
                        "SELECT EXISTS(
                             SELECT 1 FROM users
                             WHERE did = ?1 AND account_type = 'active' AND lifecycle_state = 'active'
                         )",
                    )?;
                    let mut invalid = Vec::new();
                    for did in &requested {
                        let active: bool = check.query_row([did], |row| row.get(0))?;
                        if !active {
                            invalid.push(did.as_str());
                        }
                    }
                    if !invalid.is_empty() {
                        return Err(XrpcError::bad_request(format!(
                            "Unknown or inactive recipient(s): {}",
                            invalid.join(", ")
                        )));
                    }
                    requested
                }
            };

            {
                let mut insert = tx.prepare(
                    "INSERT INTO notifications (
                         recipient_did, author_did, reason, reason_subject,
                         record_uri, record_cid, record_json, is_read, created_at
                     ) VALUES (?1, ?2, ?3, NULL, ?4, ?5, ?6, 0, ?7)",
                )?;
                for recipient_did in &recipients {
                    insert.execute(params![
                        recipient_did,
                        author_did,
                        SYSTEM_NOTICE_REASON,
                        record_uri,
                        record_cid,
                        record_json,
                        now,
                    ])?;
                }
            }

            let details_json = json!({
                "title": audit_title,
                "level": audit_level,
                "sent": recipients.len(),
                "scope": if is_all { "all" } else { "explicit" },
            })
            .to_string();
            tx.execute(
                "INSERT INTO moderation_audit_log (actor, action, target, report_id, details_json, created_at)
                 VALUES (?1, 'sendSystemNotice', ?2, NULL, ?3, ?4)",
                params![audit_actor, record_uri, details_json, now],
            )?;

            tx.commit()?;
            Ok(recipients.len())
        })
        .await
}

pub(crate) async fn send_system_notice(
    State(state): State<AppState>,
    body: Result<Json<SystemNoticeRequest>, JsonRejection>,
) -> XrpcResult<Json<Value>> {
    let Json(input) = body.map_err(|err| XrpcError::bad_request(err.body_text()))?;
    let sent = dispatch_system_notice(&state, input, "token").await?;
    Ok(Json(json!({ "sent": sent })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_https_urls_strictly() {
        assert_eq!(
            validate_https_url("https://open.oak.md/notices/1").unwrap(),
            "https://open.oak.md/notices/1"
        );
        assert_eq!(
            validate_https_url("https://open.oak.md/@alice/notices/1").unwrap(),
            "https://open.oak.md/@alice/notices/1"
        );
        for bad in [
            "",
            "   ",
            "http://open.oak.md/notices/1",
            "javascript:alert(1)",
            "ftp://open.oak.md/file",
            "https://",
            "not a url",
            "https://open.oak.md/\nheader",
            "https://user:pass@open.oak.md/notices/1",
            "https://user@open.oak.md/notices/1",
            "https://:pass@open.oak.md/notices/1",
            "https://@open.oak.md/notices/1",
        ] {
            assert!(validate_https_url(bad).is_err(), "expected invalid: {bad}");
        }
    }

    #[test]
    fn validates_title_body_and_level_limits() {
        let ok = validate_request(SystemNoticeRequest {
            title: "校".repeat(120),
            body: "正".repeat(2000),
            level: "warning".into(),
            url: None,
            recipients: None,
        })
        .unwrap();
        assert_eq!(ok.level, SystemNoticeLevel::Warning);

        assert!(
            validate_request(SystemNoticeRequest {
                title: "   ".into(),
                body: "hello".into(),
                level: "info".into(),
                url: None,
                recipients: None,
            })
            .is_err()
        );
        assert!(
            validate_request(SystemNoticeRequest {
                title: "a".repeat(121),
                body: "hello".into(),
                level: "info".into(),
                url: None,
                recipients: None,
            })
            .is_err()
        );
        assert!(
            validate_request(SystemNoticeRequest {
                title: "hi".into(),
                body: "b".repeat(2001),
                level: "info".into(),
                url: None,
                recipients: None,
            })
            .is_err()
        );
        assert!(
            validate_request(SystemNoticeRequest {
                title: "hi".into(),
                body: "hello".into(),
                level: "critical".into(),
                url: None,
                recipients: None,
            })
            .is_err()
        );
    }

    #[test]
    fn parses_valid_and_rejects_invalid_records() {
        let parsed = parse_record(&json!({
            "$type": SYSTEM_NOTICE_RECORD_TYPE,
            "title": "Notice",
            "body": "Body text",
            "level": "info",
            "url": "https://open.oak.md/info"
        }))
        .unwrap();
        assert_eq!(
            parsed,
            ParsedSystemNotice {
                title: "Notice".into(),
                body: "Body text".into(),
                level: SystemNoticeLevel::Info,
                url: Some("https://open.oak.md/info".into()),
            }
        );

        let without_url = parse_record(&json!({
            "$type": SYSTEM_NOTICE_RECORD_TYPE,
            "title": "Warn",
            "body": "Watch out",
            "level": "warning"
        }))
        .unwrap();
        assert_eq!(without_url.url, None);

        for invalid in [
            Value::Null,
            json!({}),
            json!({"$type": SYSTEM_NOTICE_RECORD_TYPE, "title": "", "body": "x", "level": "info"}),
            json!({"$type": SYSTEM_NOTICE_RECORD_TYPE, "title": "x", "body": "y", "level": "error"}),
            json!({"$type": "wrong.type", "title": "x", "body": "y", "level": "info"}),
        ] {
            assert!(parse_record(&invalid).is_none(), "expected None: {invalid}");
        }
    }
}
