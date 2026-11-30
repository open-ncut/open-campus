use crate::{
    config::{Config, MailConfig},
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use chrono::Utc;
use rand_core::{OsRng, RngCore};
use ring::hmac;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::{io, process::Stdio, time::Duration};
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
        .filter(|mail| mail.sendmail.is_absolute() && normalize_email(&mail.from).is_ok())
        .ok_or_else(|| XrpcError::service_unavailable("Account email delivery is unconfigured"))
}

async fn send_code(mail: &MailConfig, email: &str, purpose: Purpose, code: &str) -> io::Result<()> {
    let email = normalize_email(email)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error.message))?;
    let from = mail.from.trim();
    let subject = purpose.subject();
    let message = format!(
        "From: {from}\r\nTo: {email}\r\nSubject: {subject}\r\n+         Content-Type: text/plain; charset=utf-8\r\n\r\n+         Your verification code is {code}. It expires in 15 minutes.\r\n"
    );
    timeout(Duration::from_secs(10), async {
        let mut child = Command::new(&mail.sendmail)
            .args(["-i", "-t"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        {
            let mut stdin = child.stdin.take().expect("sendmail stdin is piped");
            stdin.write_all(message.as_bytes()).await?;
        }
        let status = child.wait().await?;
        if status.success() {
            Ok(())
        } else {
            Err(io::Error::other(format!("sendmail exited with {status}")))
        }
    })
    .await?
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
