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
) -> Result<(), String> {
    let program = mail
        .sendmail
        .as_deref()
        .ok_or_else(|| "sendmail path is missing".to_string())?;
    let from = mail.from.trim();
    let message = format!(
        "From: {from}\r\nTo: {email}\r\nSubject: {}\r\nDate: {}\r\nMessage-ID: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{}\r\n",
        purpose.subject(),
        Utc::now().to_rfc2822(),
        message_id(from),
        mail_body(purpose, code),
    );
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
) -> Result<(), String> {
    let email = normalize_email(email).map_err(|error| error.message)?;
    if mail
        .resend_api_key
        .as_deref()
        .is_some_and(|key| !key.trim().is_empty())
    {
        send_resend(mail, &email, purpose, code).await
    } else {
        send_sendmail(mail, &email, purpose, code).await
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
    if let Err(error) = send_code(mail, email, purpose, &code).await {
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
