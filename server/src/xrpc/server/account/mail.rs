use crate::{
    config::{Config, MailConfig},
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use chrono::Utc;
use rand_core::{OsRng, RngCore};
use ring::hmac;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::{fs, path::PathBuf, process::Stdio, time::Duration};
use tokio::{io::AsyncWriteExt, process::Command, time::timeout};

#[derive(Clone, Copy)]
pub(super) enum Purpose {
    PasswordReset,
    EmailConfirmation,
    EmailUpdate,
    AccountDeletion,
    Login,
}

impl Purpose {
    fn key(self) -> &'static str {
        match self {
            Self::PasswordReset => "password_reset",
            Self::EmailConfirmation => "email_confirmation",
            Self::EmailUpdate => "email_update",
            Self::AccountDeletion => "account_deletion",
            Self::Login => "login",
        }
    }

    fn subject(self) -> &'static str {
        match self {
            Self::PasswordReset => "Open Campus password reset",
            Self::EmailConfirmation => "Open Campus email verification",
            Self::EmailUpdate => "Open Campus email settings change",
            Self::AccountDeletion => "Open Campus account deletion",
            Self::Login => "Open Campus sign-in",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::PasswordReset => "Reset your password",
            Self::EmailConfirmation => "Verify your email",
            Self::EmailUpdate => "Confirm your new email",
            Self::AccountDeletion => "Confirm account deletion",
            Self::Login => "Sign in to Open Campus",
        }
    }

    fn lead(self) -> &'static str {
        match self {
            Self::PasswordReset => "Use this code to reset your password.",
            Self::EmailConfirmation => "Use this code to verify your email.",
            Self::EmailUpdate => "Use this code to confirm your new email.",
            Self::AccountDeletion => "Use this code to confirm account deletion.",
            Self::Login => "Use this code to sign in.",
        }
    }
}

pub(in crate::xrpc::server) fn normalize_email(email: &str) -> XrpcResult<String> {
    let email = email.trim().to_ascii_lowercase();
    let invalid = || XrpcError::bad_request_with_code("InvalidEmail", "Invalid email address");
    let (mailbox, domain) = email.split_once('@').ok_or_else(invalid)?;
    let valid_mailbox = !mailbox.is_empty()
        && mailbox.len() <= 64
        && !mailbox.starts_with('.')
        && !mailbox.ends_with('.')
        && !mailbox.contains("..")
        && mailbox
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".!#$%&'*+-/=?^_`{|}~".contains(&b));
    let valid_domain = domain.split('.').all(|label| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    if email.len() > 254 || !valid_mailbox || !valid_domain {
        return Err(invalid());
    }
    Ok(email)
}

pub(super) fn mail_config(config: &Config) -> XrpcResult<&MailConfig> {
    config
        .mail
        .as_ref()
        .filter(|mail| {
            normalize_email(&mail.from).is_ok()
                && (mail
                    .resend_api_key
                    .as_deref()
                    .is_some_and(|key| !key.trim().is_empty())
                    || mail
                        .sendmail
                        .as_deref()
                        .is_some_and(|path| path.is_absolute()))
        })
        .ok_or_else(|| XrpcError::service_unavailable("Account email delivery is unconfigured"))
}

fn message_id(from: &str) -> String {
    let domain = from
        .rsplit_once('@')
        .map_or("open-campus.local", |(_, domain)| domain);
    format!("<{}@{}>", uuid::Uuid::new_v4(), domain)
}

fn mail_body(purpose: Purpose, code: &str) -> String {
    match purpose {
        Purpose::PasswordReset => format!(
            "Your password reset code is {code}. It expires in 15 minutes.\n\nIf you did not request a password reset, you can ignore this email."
        ),
        _ => format!("Your verification code is {code}. It expires in 15 minutes."),
    }
}

/// Custom preference entry written by the client.
const ACCENT_PREF_TYPE: &str = "social.opencampus.defs#accentPref";
/// Brand blue, used when the account has no usable accent preference.
const DEFAULT_ACCENT: &str = "#006AFF";

fn preset_accent(value: &str) -> Option<&'static str> {
    match value {
        "blue" => Some("#006AFF"),
        "teal" => Some("#008378"),
        "purple" => Some("#884FF8"),
        "pink" => Some("#DD1286"),
        "orange" => Some("#C05400"),
        "indigo" => Some("#5F5DFF"),
        _ => None,
    }
}

fn normalize_hex(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].bytes().all(|b| b.is_ascii_hexdigit())
    {
        Some(trimmed.to_ascii_uppercase())
    } else {
        None
    }
}

fn resolve_accent(value: Option<&str>) -> String {
    value
        .and_then(|value| {
            preset_accent(value)
                .map(str::to_owned)
                .or_else(|| normalize_hex(value))
        })
        .unwrap_or_else(|| DEFAULT_ACCENT.to_owned())
}

fn accent_from_preferences(json: &str) -> Option<String> {
    let preferences: serde_json::Value = serde_json::from_str(json).ok()?;
    let entries = preferences.as_array()?;
    let entry = entries.iter().find(|entry| {
        entry.get("$type").and_then(serde_json::Value::as_str) == Some(ACCENT_PREF_TYPE)
    })?;

    // The client stores the resolved color so the email matches the exact
    // palette it generated. Fall back to the preset id for older entries.
    if let Some(color) = entry
        .get("color")
        .and_then(serde_json::Value::as_str)
        .and_then(normalize_hex)
    {
        return Some(color);
    }

    entry
        .get("accent")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| {
            preset_accent(value)
                .map(str::to_owned)
                .or_else(|| normalize_hex(value))
        })
}

fn hex_rgb(hex: &str) -> Option<(u8, u8, u8)> {
    let hex = normalize_hex(hex)?;
    let value = u32::from_str_radix(&hex[1..], 16).ok()?;
    Some((
        ((value >> 16) & 0xff) as u8,
        ((value >> 8) & 0xff) as u8,
        (value & 0xff) as u8,
    ))
}

fn relative_luminance((r, g, b): (u8, u8, u8)) -> f64 {
    fn channel(value: u8) -> f64 {
        let value = f64::from(value) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

fn contrast_ratio(a: &str, b: &str) -> Option<f64> {
    let a = relative_luminance(hex_rgb(a)?);
    let b = relative_luminance(hex_rgb(b)?);
    let (lighter, darker) = if a >= b { (a, b) } else { (b, a) };
    Some((lighter + 0.05) / (darker + 0.05))
}

fn header_foreground(accent: &str) -> &'static str {
    let white = contrast_ratio(accent, "#FFFFFF").unwrap_or(0.0);
    let dark = contrast_ratio(accent, "#111827").unwrap_or(0.0);
    if white >= dark { "#FFFFFF" } else { "#111827" }
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn html_body(purpose: Purpose, code: &str, accent: &str) -> String {
    let accent = normalize_hex(accent).unwrap_or_else(|| DEFAULT_ACCENT.to_owned());
    let foreground = header_foreground(&accent);
    let code = escape_html(code);
    let title = purpose.title();
    let lead = purpose.lead();

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
</head>
<body style="margin:0;padding:0;background:#F5F5F7;">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="background:#F5F5F7;padding:32px 12px;">
<tr><td align="center">
<table role="presentation" width="100%" cellpadding="0" cellspacing="0" border="0" style="max-width:560px;background:#FFFFFF;border:1px solid #E5E7EB;border-radius:14px;overflow:hidden;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;">
<tr><td style="background:{accent};padding:20px 28px;color:{foreground};font-size:18px;font-weight:700;letter-spacing:0.2px;">Open Campus</td></tr>
<tr><td style="padding:28px;">
<h1 style="margin:0 0 12px;font-size:22px;line-height:1.25;color:#111827;">{title}</h1>
<p style="margin:0 0 20px;font-size:15px;line-height:1.6;color:#4B5563;">{lead} This code expires in 15 minutes.</p>
<div style="margin:0 0 20px;padding:18px 12px;border:1px solid #E5E7EB;border-radius:10px;background:#F3F4F6;text-align:center;font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,'Liberation Mono',monospace;font-size:28px;line-height:1.2;letter-spacing:4px;font-weight:700;color:#111827;">{code}</div>
<p style="margin:0;font-size:13px;line-height:1.6;color:#6B7280;">If you didn't request this, you can safely ignore this email.</p>
</td></tr>
</table>
<p style="margin:18px 0 0;font-size:12px;line-height:1.5;color:#9CA3AF;">Open Campus &middot; This is an automated message, please do not reply.</p>
</td></tr>
</table>
</body>
</html>
"#
    )
}

fn build_sendmail_message(
    from: &str,
    email: &str,
    purpose: Purpose,
    code: &str,
    accent: &str,
) -> String {
    let boundary = format!("----=_Part_{}", uuid::Uuid::new_v4());
    let text = mail_body(purpose, code).replace('\n', "\r\n");
    let html = html_body(purpose, code, accent).replace('\n', "\r\n");
    format!(
        "From: {from}\r\nTo: {email}\r\nSubject: {}\r\nDate: {}\r\nMessage-ID: {}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"{boundary}\"\r\n\r\n--{boundary}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{text}\r\n\r\n--{boundary}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{html}\r\n\r\n--{boundary}--\r\n",
        purpose.subject(),
        Utc::now().to_rfc2822(),
        message_id(from),
    )
}

/// Temporary file that removes itself when the mail request finishes. Resend
/// needs a JSON body on disk because the authorization header travels over
/// stdin, keeping the API key out of the process argument list.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

async fn send_resend(
    mail: &MailConfig,
    email: &str,
    purpose: Purpose,
    code: &str,
    accent: &str,
) -> Result<(), String> {
    let api_key = mail
        .resend_api_key
        .as_deref()
        .ok_or_else(|| "Resend API key is missing".to_string())?;
    let payload = serde_json::json!({
        "from": mail.from.trim(),
        "to": [email],
        "subject": purpose.subject(),
        "text": mail_body(purpose, code),
        "html": html_body(purpose, code, accent),
    });
    let body = serde_json::to_vec(&payload)
        .map_err(|error| format!("encode Resend payload failed: {error}"))?;
    let path =
        std::env::temp_dir().join(format!("open-campus-resend-{}.json", uuid::Uuid::new_v4()));
    fs::write(&path, body).map_err(|error| format!("write Resend payload failed: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    let _guard = TempFile(path.clone());
    let mut child = Command::new(&mail.curl)
        .args([
            "--silent",
            "--show-error",
            "--fail-with-body",
            "--max-time",
            "10",
            "--request",
            "POST",
            &mail.resend_url,
            "--header",
            "@-",
            "--data-binary",
        ])
        .arg(format!("@{}", path.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| format!("spawn curl failed: {error}"))?;
    {
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| "curl stdin is unavailable".to_string())?;
        let headers =
            format!("Authorization: Bearer {api_key}\r\nContent-Type: application/json\r\n");
        stdin
            .write_all(headers.as_bytes())
            .await
            .map_err(|error| format!("write Resend headers failed: {error}"))?;
    }
    let output = timeout(Duration::from_secs(15), child.wait_with_output())
        .await
        .map_err(|_| "Resend request timed out".to_string())?
        .map_err(|error| format!("wait for curl failed: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    Err(format!(
        "Resend request failed ({}): {} {}",
        output.status,
        stderr.trim(),
        stdout.trim()
    ))
}

async fn send_sendmail(
    mail: &MailConfig,
    email: &str,
    purpose: Purpose,
    code: &str,
    accent: &str,
) -> Result<(), String> {
    let program = mail
        .sendmail
        .as_deref()
        .ok_or_else(|| "sendmail path is missing".to_string())?;
    let from = mail.from.trim();
    let message = build_sendmail_message(from, email, purpose, code, accent);
    timeout(Duration::from_secs(10), async {
        let mut child = Command::new(program)
            .args(["-i", "-t"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("spawn sendmail failed: {error}"))?;
        {
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| "sendmail stdin is unavailable".to_string())?;
            stdin
                .write_all(message.as_bytes())
                .await
                .map_err(|error| format!("write sendmail message failed: {error}"))?;
        }
        let status = child
            .wait()
            .await
            .map_err(|error| format!("wait for sendmail failed: {error}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("sendmail exited with {status}"))
        }
    })
    .await
    .map_err(|_| "sendmail timed out".to_string())?
}

async fn send_code(
    mail: &MailConfig,
    email: &str,
    purpose: Purpose,
    code: &str,
    accent: &str,
) -> Result<(), String> {
    let email = normalize_email(email).map_err(|error| error.message)?;
    if mail
        .resend_api_key
        .as_deref()
        .is_some_and(|key| !key.trim().is_empty())
    {
        send_resend(mail, &email, purpose, code, accent).await
    } else {
        send_sendmail(mail, &email, purpose, code, accent).await
    }
}

fn generate_code() -> String {
    const ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
    let entropy = OsRng.next_u64();
    let mut code = String::with_capacity(11);
    for i in 0..10 {
        if i == 5 {
            code.push('-');
        }
        code.push(char::from(ALPHABET[((entropy >> (i * 5)) & 31) as usize]));
    }
    code
}

pub(super) fn token_hash(config: &Config, purpose: Purpose, token: &str) -> hmac::Tag {
    let key = hmac::Key::new(hmac::HMAC_SHA256, config.key_secret.as_bytes());
    let normalized = token.trim().replace('-', "").to_ascii_uppercase();
    hmac::sign(
        &key,
        format!("account-email:{}:{normalized}", purpose.key()).as_bytes(),
    )
}

async fn load_accent(state: &AppState, did: &str) -> String {
    let user_did = did.to_owned();
    let stored = state
        .db
        .read(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT preferences_json FROM user_preferences WHERE user_did = ?1",
                    params![user_did],
                    |row| row.get::<_, String>(0),
                )
                .optional()?)
        })
        .await;

    match stored {
        Ok(Some(json)) => resolve_accent(accent_from_preferences(&json).as_deref()),
        Ok(None) => DEFAULT_ACCENT.to_owned(),
        Err(error) => {
            tracing::warn!(?error, "Failed to read accent preference for account email");
            DEFAULT_ACCENT.to_owned()
        }
    }
}

pub(super) async fn issue_code(
    state: &AppState,
    did: &str,
    email: &str,
    purpose: Purpose,
) -> XrpcResult<()> {
    let mail = mail_config(&state.config)?;
    let code = generate_code();
    let digest = token_hash(&state.config, purpose, &code);
    let user_did = did.to_owned();
    let address = email.to_owned();
    let now = Utc::now().timestamp();
    let stored = state.db.write(move |conn| {
        conn.execute(
            "DELETE FROM account_email_tokens WHERE expires_at <= ?1",
            params![now],
        )?;
        Ok(conn.execute(
            "INSERT INTO account_email_tokens(user_did, purpose, email, token_hash, created_at, expires_at)
             SELECT did, ?2, ?3, ?4, ?5, ?6 FROM users WHERE did = ?1 AND email = ?3
             ON CONFLICT(user_did, purpose) DO UPDATE SET
                email = excluded.email, token_hash = excluded.token_hash,
                created_at = excluded.created_at, expires_at = excluded.expires_at
             WHERE account_email_tokens.created_at <= ?5 - 30 OR account_email_tokens.email != ?3",
            params![user_did, purpose.key(), address, digest.as_ref(), now, now + 900],
        )? == 1)
    }).await?;
    if !stored {
        // Keep a previously sent code usable during the resend interval.
        return Ok(());
    }
    let accent = load_accent(state, did).await;
    if let Err(error) = send_code(mail, email, purpose, &code, &accent).await {
        tracing::warn!(%error, purpose = purpose.key(), "Failed to deliver account email");
        state
            .db
            .write(move |conn| {
                conn.execute(
                    "DELETE FROM account_email_tokens WHERE purpose = ?1 AND token_hash = ?2",
                    params![purpose.key(), digest.as_ref()],
                )?;
                Ok(())
            })
            .await?;
        return Err(XrpcError::service_unavailable(
            "Account email could not be delivered",
        ));
    }
    Ok(())
}

pub(super) fn verify_code(
    conn: &Connection,
    purpose: Purpose,
    digest: &hmac::Tag,
    expected_did: Option<&str>,
) -> XrpcResult<String> {
    let entry = conn
        .query_row(
            "SELECT t.user_did, t.expires_at
         FROM account_email_tokens t JOIN users u ON u.did = t.user_did AND u.email = t.email
         WHERE t.purpose = ?1 AND t.token_hash = ?2",
            params![purpose.key(), digest.as_ref()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
        )
        .optional()?;
    let (did, expires_at) = entry
        .filter(|(did, _)| expected_did.is_none_or(|expected| expected == did))
        .ok_or_else(|| {
            XrpcError::bad_request_with_code("InvalidToken", "Invalid verification code")
        })?;
    if expires_at <= Utc::now().timestamp() {
        return Err(XrpcError::bad_request_with_code(
            "ExpiredToken",
            "Verification code expired",
        ));
    }
    Ok(did)
}

pub(super) fn consume_code(
    tx: &Transaction<'_>,
    purpose: Purpose,
    digest: &hmac::Tag,
    expected_did: Option<&str>,
) -> XrpcResult<String> {
    let did = verify_code(tx, purpose, digest, expected_did)?;
    tx.execute(
        "DELETE FROM account_email_tokens WHERE user_did = ?1 AND purpose = ?2",
        params![did, purpose.key()],
    )?;
    Ok(did)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_preset_and_custom_accents() {
        assert_eq!(resolve_accent(Some("blue")), "#006AFF");
        assert_eq!(resolve_accent(Some("teal")), "#008378");
        assert_eq!(resolve_accent(Some("#a1b2c3")), "#A1B2C3");
        assert_eq!(resolve_accent(Some("mystery")), DEFAULT_ACCENT);
        assert_eq!(resolve_accent(None), DEFAULT_ACCENT);
    }

    #[test]
    fn reads_accent_from_preferences_json() {
        let accent = r#"[{"$type":"social.opencampus.defs#accentPref","accent":"pink"}]"#;
        assert_eq!(accent_from_preferences(accent).as_deref(), Some("#DD1286"));

        let color = r##"[{"$type":"social.opencampus.defs#accentPref","accent":"pink","color":"#123456"}]"##;
        assert_eq!(accent_from_preferences(color).as_deref(), Some("#123456"));

        let both = r##"[{"$type":"social.opencampus.defs#accentPref","accent":"mystery","color":"#a1b2c3"}]"##;
        assert_eq!(accent_from_preferences(both).as_deref(), Some("#A1B2C3"));

        assert_eq!(accent_from_preferences("[]"), None);
        assert_eq!(
            accent_from_preferences(r#"[{"$type":"social.opencampus.defs#accentPref"}]"#),
            None
        );
        assert_eq!(accent_from_preferences("not json"), None);
    }

    #[test]
    fn picks_readable_header_foreground() {
        assert_eq!(header_foreground("#006AFF"), "#FFFFFF");
        assert_eq!(header_foreground("#FFF7A8"), "#111827");
    }

    #[test]
    fn escapes_html_values() {
        assert_eq!(escape_html("a&b<c>\"d\""), "a&amp;b&lt;c&gt;&quot;d&quot;");
    }

    #[test]
    fn html_uses_accent_and_escapes_code() {
        let html = html_body(Purpose::PasswordReset, "AB-CD<&", "#008378");
        assert!(html.contains("#008378"));
        assert!(html.contains("AB-CD&lt;&amp;"));
        assert!(html.contains("Reset your password"));
        assert!(!html.contains("<img"));
    }

    #[test]
    fn sendmail_message_is_multipart_alternative() {
        let message = build_sendmail_message(
            "no-reply@example.com",
            "user@example.com",
            Purpose::Login,
            "ABCDE-FGHIJ",
            "#5F5DFF",
        );
        assert!(message.contains("MIME-Version: 1.0"));
        assert!(message.contains("multipart/alternative"));
        assert!(message.contains("Content-Type: text/plain"));
        assert!(message.contains("Content-Type: text/html"));
        assert!(message.contains("#5F5DFF"));
        assert!(message.contains("ABCDE-FGHIJ"));
        assert!(message.contains("Sign in to Open Campus"));
    }
}
