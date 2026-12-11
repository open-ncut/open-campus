use crate::{
    auth::{
        ADMIN_COOKIE_NAME, Claims, SCOPE_ADMIN, admin_clear_cookie_header, admin_set_cookie_header,
        decode_any_token, extract_cookie_values, issue_admin_token, normalize_handle,
        revoke_session, verify_password, verify_token,
    },
    security::{limit_auth_session, verify_same_origin},
    state::AppState,
    xrpc::{XrpcError, XrpcResult, server::verify_login_factor},
};
use axum::{
    Extension, Form, Router,
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;

const ADMIN_CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' blob: data:; font-src 'self'; connect-src 'self'; frame-src 'none'; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

#[derive(Debug, Clone)]
pub struct AdminSession {
    pub did: String,
    pub handle: String,
    pub claims: Claims,
}

#[derive(Debug, Deserialize)]
pub(crate) struct AdminLoginForm {
    pub identifier: String,
    pub password: String,
    #[serde(default)]
    pub auth_factor_token: Option<String>,
}

struct AdminLoginCandidate {
    did: String,
    email: Option<String>,
    email_auth_factor: bool,
    version: u64,
    password_hash: String,
    is_admin: bool,
}

pub(crate) fn routes(state: &AppState) -> Router<AppState> {
    let login_post = Router::new()
        .route("/admin/ui/login", post(login_submit))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            limit_auth_session,
        ));

    let public_ui = Router::new()
        .route("/admin/ui/login", get(login_page))
        .merge(login_post)
        .route("/admin/ui/logout", post(logout_submit));

    let protected_ui = Router::new()
        .route("/admin/ui", get(dashboard_placeholder))
        .route("/admin/ui/", get(dashboard_placeholder))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_admin_session,
        ));

    public_ui
        .merge(protected_ui)
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            require_same_origin_post,
        ))
        .route_layer(middleware::from_fn(admin_security_headers))
}

pub(crate) async fn admin_security_headers(req: Request, next: Next) -> Response {
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    if !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("same-origin"),
    );
    headers.insert(
        header::HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex, nofollow, noarchive"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(ADMIN_CSP),
    );
    resp
}

pub(crate) async fn require_same_origin_post(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    if !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS)
        && !verify_same_origin(req.headers(), &state.config)
    {
        return (StatusCode::FORBIDDEN, "Cross-site request rejected").into_response();
    }
    next.run(req).await
}

pub(crate) async fn authenticate_admin_cookie(
    state: &AppState,
    headers: &HeaderMap,
) -> XrpcResult<Option<AdminSession>> {
    const MAX_VERIFIED_CANDIDATES: usize = 4;

    let mut verified_claims = Vec::new();
    let secret = &state.config.jwt_secret;

    for token in extract_cookie_values(headers, ADMIN_COOKIE_NAME) {
        if verified_claims.len() >= MAX_VERIFIED_CANDIDATES {
            break;
        }
        if let Some(claims) = verify_token(token, secret, SCOPE_ADMIN)
            && !claims.app_password
        {
            verified_claims.push(claims);
        }
    }

    if verified_claims.is_empty() {
        return Ok(None);
    }

    state
        .db
        .read(move |conn| -> XrpcResult<Option<AdminSession>> {
            for claims in verified_claims {
                let row: Option<(String, i64, String, String, i64, bool)> = conn
                    .query_row(
                        "SELECT u.handle,
                                u.is_external,
                                u.account_type,
                                u.lifecycle_state,
                                COALESCE(s.version, 0),
                                EXISTS(SELECT 1 FROM admins a WHERE a.did = u.did)
                         FROM users u
                         LEFT JOIN account_session_versions s ON s.user_did = u.did
                         WHERE u.did = ?1",
                        params![&claims.sub],
                        |r| {
                            Ok((
                                r.get(0)?,
                                r.get(1)?,
                                r.get(2)?,
                                r.get(3)?,
                                r.get(4)?,
                                r.get(5)?,
                            ))
                        },
                    )
                    .optional()?;

                let Some((handle, is_external, account_type, lifecycle_state, version, is_admin)) =
                    row
                else {
                    continue;
                };

                if is_external == 0
                    && account_type == "active"
                    && lifecycle_state == "active"
                    && i64::try_from(claims.session_version).ok() == Some(version)
                    && is_admin
                {
                    return Ok(Some(AdminSession {
                        did: claims.sub.clone(),
                        handle,
                        claims,
                    }));
                }
            }
            Ok(None)
        })
        .await
}

pub(crate) async fn require_admin_session(
    State(state): State<AppState>,
    mut req: Request,
    next: Next,
) -> Response {
    let had_cookie = !extract_cookie_values(req.headers(), ADMIN_COOKIE_NAME).is_empty();
    let is_htmx = req
        .headers()
        .get("hx-request")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("true"));
    let is_get = *req.method() == Method::GET;

    match authenticate_admin_cookie(&state, req.headers()).await {
        Ok(Some(session)) => {
            req.extensions_mut().insert(session);
            next.run(req).await
        }
        Ok(None) => {
            let mut resp = if is_htmx {
                let mut r = (StatusCode::UNAUTHORIZED, "Admin session required").into_response();
                r.headers_mut().insert(
                    header::HeaderName::from_static("hx-redirect"),
                    HeaderValue::from_static("/admin/ui/login"),
                );
                r
            } else if is_get {
                Redirect::to("/admin/ui/login").into_response()
            } else {
                (StatusCode::UNAUTHORIZED, "Admin session required").into_response()
            };
            if had_cookie {
                resp.headers_mut()
                    .append(header::SET_COOKIE, admin_clear_cookie_header(&state.config));
            }
            resp
        }
        Err(err) => err.into_response(),
    }
}

async fn login_page(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if matches!(
        authenticate_admin_cookie(&state, &headers).await,
        Ok(Some(_))
    ) {
        return Redirect::to("/admin/ui/").into_response();
    }
    (StatusCode::OK, Html(render_login_html("", None, false))).into_response()
}

async fn login_submit(
    State(state): State<AppState>,
    Form(input): Form<AdminLoginForm>,
) -> Response {
    let raw_identifier = input.identifier.trim().to_owned();
    let identifier = raw_identifier.trim_start_matches('@').to_ascii_lowercase();
    let normalized = normalize_handle(&identifier, &state.config.domain);

    let candidate = match state
        .db
        .read(move |conn| -> XrpcResult<Option<AdminLoginCandidate>> {
            let direct_match = "lower(u.handle) IN (?1, ?2) OR lower(u.email) = ?1 OR u.did = ?1";
            let query = format!(
                "SELECT u.did, u.email, u.email_auth_factor, COALESCE(s.version, 0),
                        u.password_hash, EXISTS(SELECT 1 FROM admins a WHERE a.did = u.did)
                 FROM users u
                 LEFT JOIN account_session_versions s ON s.user_did = u.did
                 WHERE u.is_external = 0
                   AND u.account_type = 'active'
                   AND u.lifecycle_state = 'active'
                   AND u.password_hash IS NOT NULL
                   AND ({direct_match} OR EXISTS (
                       SELECT 1 FROM handle_aliases WHERE did = u.did AND lower(old_handle) IN (?1, ?2)
                   ))
                 ORDER BY ({direct_match}) DESC LIMIT 1"
            );
            conn.query_row(&query, params![identifier, normalized], |row| {
                let version: i64 = row.get(3)?;
                let version = u64::try_from(version)
                    .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(3, version))?;
                Ok(AdminLoginCandidate {
                    did: row.get(0)?,
                    email: row.get(1)?,
                    email_auth_factor: row.get(2)?,
                    version,
                    password_hash: row.get(4)?,
                    is_admin: row.get(5)?,
                })
            })
            .optional()
            .map_err(XrpcError::from)
        })
        .await
    {
        Ok(Some(c)) => c,
        Ok(None) => {
            return (
                StatusCode::UNAUTHORIZED,
                Html(render_login_html(
                    &raw_identifier,
                    Some("账号或主密码错误（管理后台不支持 App Password）"),
                    false,
                )),
            )
                .into_response();
        }
        Err(err) => return err.into_response(),
    };

    // Only verify against the account's primary password hash. App Passwords
    // (including privileged ones) are never checked or accepted for admin login.
    let hash = candidate.password_hash.clone();
    let password = input.password;
    let verified = match state
        .password_task(move || Ok(verify_password(&password, &hash)))
        .await
    {
        Ok(v) => v,
        Err(err) => return err.into_response(),
    };

    if !verified {
        return (
            StatusCode::UNAUTHORIZED,
            Html(render_login_html(
                &raw_identifier,
                Some("账号或主密码错误（管理后台不支持 App Password）"),
                false,
            )),
        )
            .into_response();
    }

    if !candidate.is_admin {
        return (
            StatusCode::FORBIDDEN,
            Html(render_login_html(
                &raw_identifier,
                Some("该账号不在管理员名单中"),
                false,
            )),
        )
            .into_response();
    }

    if candidate.email_auth_factor {
        let Some(email) = candidate.email.as_deref() else {
            return XrpcError::internal("Two-factor authentication requires an email address")
                .into_response();
        };
        if let Err(err) = verify_login_factor(
            &state,
            &candidate.did,
            email,
            input.auth_factor_token.as_deref(),
        )
        .await
        {
            return (
                StatusCode::UNAUTHORIZED,
                Html(render_login_html(&raw_identifier, Some(&err.message), true)),
            )
                .into_response();
        }
    }

    let token = match issue_admin_token(&candidate.did, &state.config.jwt_secret, candidate.version)
    {
        Ok(t) => t,
        Err(err) => return XrpcError::internal(err).into_response(),
    };
    let cookie = match admin_set_cookie_header(&state.config, &token) {
        Ok(c) => c,
        Err(err) => return XrpcError::internal(err).into_response(),
    };

    ([(header::SET_COOKIE, cookie)], Redirect::to("/admin/ui/")).into_response()
}

async fn logout_submit(State(state): State<AppState>, headers: HeaderMap) -> Response {
    for token in extract_cookie_values(&headers, ADMIN_COOKIE_NAME) {
        if let Some(claims) = decode_any_token(token, &state.config.jwt_secret)
            && claims.scope == SCOPE_ADMIN
        {
            revoke_session(&state.db, &claims);
        }
    }
    (
        [(header::SET_COOKIE, admin_clear_cookie_header(&state.config))],
        Redirect::to("/admin/ui/login"),
    )
        .into_response()
}

async fn dashboard_placeholder(Extension(session): Extension<AdminSession>) -> Html<String> {
    let handle = escape_html(&session.handle);
    let did = escape_html(&session.did);
    Html(format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><title>Open Campus Admin</title></head>\
        <body><h1>Open Campus 管理后台</h1>\
        <p>已登录：{handle} (<code>{did}</code>)</p>\
        <form method=\"post\" action=\"/admin/ui/logout\"><button type=\"submit\">退出登录</button></form>\
        </body></html>"
    ))
}

fn escape_html(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render_login_html(identifier: &str, error: Option<&str>, need_factor: bool) -> String {
    let id_escaped = escape_html(identifier);
    let error_html = error
        .map(|msg| format!("<p role=\"alert\">{}</p>", escape_html(msg)))
        .unwrap_or_default();
    let factor_html = if need_factor {
        "<div><label for=\"auth_factor_token\">邮箱验证码</label><input id=\"auth_factor_token\" name=\"auth_factor_token\" type=\"text\" autocomplete=\"one-time-code\"></div>"
    } else {
        ""
    };
    format!(
        "<!doctype html><html lang=\"zh-CN\"><head><meta charset=\"utf-8\"><title>管理员登录 - Open Campus</title></head>\
        <body><h1>Open Campus 管理后台登录</h1>\
        {error_html}\
        <form method=\"post\" action=\"/admin/ui/login\">\
        <div><label for=\"identifier\">账号（Handle / 邮箱 / DID）</label><input id=\"identifier\" name=\"identifier\" type=\"text\" value=\"{id_escaped}\" required></div>\
        <div><label for=\"password\">主密码</label><input id=\"password\" name=\"password\" type=\"password\" required></div>\
        {factor_html}\
        <div><button type=\"submit\">登录</button></div>\
        </form></body></html>"
    )
}
