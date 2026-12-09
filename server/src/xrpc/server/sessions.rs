use super::{account::verify_login_factor, password_task};
use crate::{
    auth::{
        SCOPE_REFRESH, blob_clear_cookie_header, blob_cookie_name, blob_set_cookie_header,
        decode_any_token, extract_bearer, extract_cookie_values, issue_versioned_tokens,
        normalize_handle, require_viewer_did, revoke_session, try_revoke_jti, verify_password,
        verify_token,
    },
    plc::resolve_plc_did_doc,
    state::AppState,
    xrpc::{XrpcError, XrpcResult},
};
use axum::{
    Json,
    extract::State,
    http::{HeaderMap, header},
    response::{IntoResponse, Response},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;
use serde_json::{Value, json};

const SESSION_COLUMNS: &str = "u.did, u.handle, u.email, u.email_confirmed, u.email_auth_factor,
    u.lifecycle_state, COALESCE(s.version, 0)";
const SESSION_SOURCE: &str = "users u LEFT JOIN account_session_versions s ON s.user_did = u.did";

struct SessionAccount {
    did: String,
    handle: String,
    email: Option<String>,
    email_confirmed: bool,
    email_auth_factor: bool,
    lifecycle_state: String,
    version: u64,
}

impl SessionAccount {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let version: i64 = row.get(6)?;
        Ok(Self {
            did: row.get(0)?,
            handle: row.get(1)?,
            email: row.get(2)?,
            email_confirmed: row.get(3)?,
            email_auth_factor: row.get(4)?,
            lifecycle_state: row.get(5)?,
            version: u64::try_from(version)
                .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(6, version))?,
        })
    }

    fn by_did(conn: &Connection, did: &str) -> XrpcResult<Self> {
        conn.query_row(
            &format!("SELECT {SESSION_COLUMNS} FROM {SESSION_SOURCE} WHERE u.did = ?1"),
            [did],
            Self::from_row,
        )
        .optional()?
        .ok_or_else(|| XrpcError::unauthorized("Session account not found"))
    }

    fn response(self, did_doc: Option<Value>, tokens: Option<(String, String)>) -> Json<Value> {
        let active = self.lifecycle_state == "active";
        let mut response = json!({
            "did": self.did,
            "handle": self.handle,
            "emailConfirmed": self.email_confirmed,
            "emailAuthFactor": self.email_auth_factor,
            "active": active,
        });
        if let Some(email) = self.email {
            response["email"] = json!(email);
        }
        if let Some(did_doc) = did_doc {
            response["didDoc"] = did_doc;
        }
        if let Some((access, refresh)) = tokens {
            response["accessJwt"] = json!(access);
            response["refreshJwt"] = json!(refresh);
        }
        if !active {
            response["status"] = json!(self.lifecycle_state);
        }
        Json(response)
    }

    fn tokens(
        &self,
        state: &AppState,
        app_password: bool,
        privileged: bool,
        app_password_id: Option<&str>,
    ) -> XrpcResult<(String, String)> {
        issue_versioned_tokens(
            &self.did,
            &state.config.jwt_secret,
            app_password,
            privileged,
            self.version,
            app_password_id,
        )
        .map_err(XrpcError::internal)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateSessionInput {
    pub identifier: String,
    pub password: String,
    pub auth_factor_token: Option<String>,
}

struct AppPassword {
    id: String,
    hash: String,
    privileged: bool,
}

enum AuthenticatedBy {
    PrimaryPassword,
    AppPassword { id: String, privileged: bool },
}

pub async fn create_session(
    State(state): State<AppState>,
    Json(input): Json<CreateSessionInput>,
) -> XrpcResult<Response> {
    let identifier = input
        .identifier
        .trim()
        .trim_start_matches('@')
        .to_ascii_lowercase();
    let normalized = normalize_handle(&identifier, &state.config.domain);
    let config = state.config.clone();
    let (account, did_doc, hash, app_passwords) = state
        .db
        .read(move |conn| {
            let direct_match = "lower(u.handle) IN (?1, ?2) OR lower(u.email) = ?1 OR u.did = ?1";
            let query = format!(
                "SELECT {SESSION_COLUMNS}, u.password_hash FROM {SESSION_SOURCE}
             WHERE u.lifecycle_state IN ('active', 'deactivated') AND u.password_hash IS NOT NULL
               AND ({direct_match} OR EXISTS (
                   SELECT 1 FROM handle_aliases WHERE did = u.did AND lower(old_handle) IN (?1, ?2)
               ))
             ORDER BY ({direct_match}) DESC LIMIT 1"
            );
            let (account, hash) = conn
                .query_row(&query, params![identifier, normalized], |row| {
                    Ok((SessionAccount::from_row(row)?, row.get::<_, String>(7)?))
                })
                .optional()?
                .ok_or_else(invalid_credentials)?;
            let did_doc = resolve_plc_did_doc(conn, &config, &account.did);
            let mut stmt = conn.prepare(
                "SELECT id, password_hash, privileged FROM app_passwords
             WHERE user_did = ?1 AND revoked_at IS NULL",
            )?;
            let app_passwords = stmt
                .query_map([&account.did], |row| {
                    Ok(AppPassword {
                        id: row.get(0)?,
                        hash: row.get(1)?,
                        privileged: row.get(2)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok((account, did_doc, hash, app_passwords))
        })
        .await?;
    let auth = password_task(&state, move || {
        Ok(if verify_password(&input.password, &hash) {
            Some(AuthenticatedBy::PrimaryPassword)
        } else {
            app_passwords
                .into_iter()
                .find(|credential| verify_password(&input.password, &credential.hash))
                .map(|credential| AuthenticatedBy::AppPassword {
                    id: credential.id,
                    privileged: credential.privileged,
                })
        })
    })
    .await?;
    let authentication = auth.ok_or_else(invalid_credentials)?;
    if account.email_auth_factor && matches!(authentication, AuthenticatedBy::PrimaryPassword) {
        let email = account.email.as_deref().ok_or_else(|| {
            XrpcError::internal("Two-factor authentication requires an email address")
        })?;
        verify_login_factor(
            &state,
            &account.did,
            email,
            input.auth_factor_token.as_deref(),
        )
        .await?;
    }
    let tokens = match authentication {
        AuthenticatedBy::PrimaryPassword => account.tokens(&state, false, true, None)?,
        AuthenticatedBy::AppPassword { id, privileged } => {
            account.tokens(&state, true, privileged, Some(&id))?
        }
    };
    let cookie = blob_set_cookie_header(&state.config, &tokens.0).map_err(XrpcError::internal)?;
    Ok((
        [(header::SET_COOKIE, cookie)],
        account.response(did_doc, Some(tokens)),
    )
        .into_response())
}

fn invalid_credentials() -> XrpcError {
    XrpcError::unauthorized("Invalid identifier or password")
}

pub async fn get_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Json<Value>> {
    let did =
        require_viewer_did(&headers, &state.config.jwt_secret).map_err(XrpcError::unauthorized)?;
    state
        .db
        .read(move |conn| {
            let account = SessionAccount::by_did(conn, &did)?;
            Ok(account.response(resolve_plc_did_doc(conn, &state.config, &did), None))
        })
        .await
}

pub async fn refresh_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> XrpcResult<Response> {
    let token =
        extract_bearer(&headers).ok_or_else(|| XrpcError::unauthorized("Missing refresh token"))?;
    let claims = verify_token(token, &state.config.jwt_secret, SCOPE_REFRESH)
        .ok_or_else(|| XrpcError::unauthorized("Invalid or expired refresh token"))?;
    if claims.app_password && claims.app_password_id.is_none() {
        return Err(XrpcError::unauthorized(
            "Sign in again with the app password",
        ));
    }
    let (account, did_doc) = state
        .db
        .read({
            let config = state.config.clone();
            let did = claims.sub.clone();
            move |conn| {
                Ok((
                    SessionAccount::by_did(conn, &did)?,
                    resolve_plc_did_doc(conn, &config, &did),
                ))
            }
        })
        .await?;
    if claims.session_version != account.version {
        return Err(XrpcError::unauthorized("Session has expired"));
    }
    if !try_revoke_jti(&state.db, &claims) {
        return Err(XrpcError::unauthorized("Refresh token already used"));
    }
    let tokens = account.tokens(
        &state,
        claims.app_password,
        claims.privileged,
        claims.app_password_id.as_deref(),
    )?;
    let cookie = blob_set_cookie_header(&state.config, &tokens.0).map_err(XrpcError::internal)?;
    Ok((
        [(header::SET_COOKIE, cookie)],
        account.response(did_doc, Some(tokens)),
    )
        .into_response())
}

pub async fn delete_session(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let token = extract_bearer(&headers).or_else(|| {
        extract_cookie_values(&headers, blob_cookie_name(&state.config))
            .into_iter()
            .next()
    });
    if let Some(token) = token
        && let Some(claims) = decode_any_token(token, &state.config.jwt_secret)
    {
        revoke_session(&state.db, &claims);
    }
    (
        [(header::SET_COOKIE, blob_clear_cookie_header(&state.config))],
        Json(json!({})),
    )
        .into_response()
}
