use crate::{
    admin::{AdminEntry, auth::AdminSession, list_admins_conn},
    invite::{
        AdminInviteRow, AdminIssueOptions, AdminIssuedInvite, AdminListFilter, AdminListStatus,
        AdminRevokeTarget, INVITE_TTL_DAYS, InviteOrigin, InviteStatus, admin_issue_tx, admin_list,
        admin_revoke_tx,
    },
    state::AppState,
    xrpc::{
        XrpcError, XrpcResult,
        misc::{AllSyncStatus, load_all_sync_status},
        moderation::{
            Action, AdminReport, AppealEntry, AppealStatus, AuditEntry, ReportDetail, ReportLink,
            ReportedPostPreview, Status, Subject, execute_action, load_appeals, load_audit,
            load_report_detail, load_reports,
        },
        notification::{SystemNoticeRequest, dispatch_system_notice},
        share::{ShareStats, load_share_stats_for_days},
    },
};
use askama::Template;
use axum::{
    Extension, Form, Router,
    extract::{Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use campus_core::db::{SyncHealthSummary, load_sync_health_summary};
use chrono::Utc;
use rusqlite::{TransactionBehavior, params};
use serde::Deserialize;
use serde_json::json;

pub const HTMX_VERSION: &str = "2.0.4";
pub const HTMX_SHA256: &str = "e209dda5c8235479f3166defc7750e1dbcd5a5c1808b7792fc2e6733768fb447";
const HTMX_JS: &str = include_str!("assets/htmx.min.js");
const ADMIN_CSS: &str = include_str!("assets/admin.css");

pub(crate) fn static_routes() -> Router<AppState> {
    Router::new()
        .route("/admin/ui/static/htmx-2.0.4.min.js", get(serve_htmx))
        .route("/admin/ui/static/admin.css", get(serve_css))
        .route("/admin/ui/static/admin.js", get(serve_admin_js))
}

pub(crate) fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/admin/ui", get(overview_page))
        .route("/admin/ui/", get(overview_page))
        .route("/admin/ui/sync/status", get(sync_status_partial))
        .route("/admin/ui/reports", get(reports_page))
        .route("/admin/ui/reports/{id}", get(report_detail_page))
        .route("/admin/ui/reports/{id}/action", post(report_action_submit))
        .route("/admin/ui/appeals", get(appeals_page))
        .route(
            "/admin/ui/appeals/{action_id}/resolve",
            post(appeal_resolve_submit),
        )
        .route("/admin/ui/audit", get(audit_page))
        .route("/admin/ui/share", get(share_page))
        .route("/admin/ui/notices", get(notices_page).post(notices_submit))
        .route("/admin/ui/invites", get(invites_page))
        .route("/admin/ui/invites/issue", post(invites_issue_submit))
        .route("/admin/ui/invites/revoke", post(invites_revoke_submit))
        .route("/admin/ui/admins", get(admins_page))
}

pub(crate) fn render_template<T: Template>(status: StatusCode, template: T) -> Response {
    match template.render() {
        Ok(html) => (status, Html(html)).into_response(),
        Err(err) => {
            tracing::error!(%err, "Failed to render admin template");
            (StatusCode::INTERNAL_SERVER_ERROR, "Template render error").into_response()
        }
    }
}

fn is_htmx(headers: &HeaderMap) -> bool {
    headers
        .get("hx-request")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("true"))
}

async fn serve_htmx() -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/javascript; charset=utf-8"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=31536000, immutable"),
            ),
        ],
        HTMX_JS,
    )
        .into_response()
}

async fn serve_admin_js() -> impl IntoResponse {
    (
        [(
            header::CONTENT_TYPE,
            "application/javascript; charset=utf-8",
        )],
        include_str!("assets/admin.js"),
    )
}

async fn serve_css() -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/css; charset=utf-8"),
            ),
            (
                header::CACHE_CONTROL,
                HeaderValue::from_static("public, max-age=3600"),
            ),
        ],
        ADMIN_CSS,
    )
        .into_response()
}

#[derive(Template)]
#[template(path = "admin/login.html")]
pub(crate) struct LoginTemplate<'a> {
    pub identifier: &'a str,
    pub error: Option<&'a str>,
    pub need_factor: bool,
}

#[derive(Template)]
#[template(path = "admin/overview.html")]
struct OverviewTemplate<'a> {
    nav: &'static str,
    admin_handle: &'a str,
    overview: Overview,
}

#[derive(Template)]
#[template(path = "admin/partials/sync_table.html")]
struct SyncTablePartialTemplate {
    overview: Overview,
}

struct Overview {
    open_reports: i64,
    pending_appeals: i64,
    health: SyncHealthSummary,
    stale_minutes: i64,
    sync: AllSyncStatus,
}

async fn load_overview(state: &AppState) -> XrpcResult<Overview> {
    let stale_minutes = state.config.sync_stale_minutes;
    let sync = load_all_sync_status(state).await?;
    state
        .db
        .read(move |conn| {
            let (open_reports, pending_appeals) = conn.query_row(
                "SELECT (SELECT COUNT(*) FROM moderation_reports WHERE status = 'open'),
                    (SELECT COUNT(*) FROM moderation_inbox_appeals WHERE resolved_at IS NULL)",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            Ok(Overview {
                open_reports,
                pending_appeals,
                health: load_sync_health_summary(conn, stale_minutes)?,
                stale_minutes,
                sync,
            })
        })
        .await
}

async fn overview_page(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
) -> Response {
    match load_overview(&state).await {
        Ok(overview) => render_template(
            StatusCode::OK,
            OverviewTemplate {
                nav: "overview",
                admin_handle: &session.handle,
                overview,
            },
        ),
        Err(err) => err.into_response(),
    }
}

async fn sync_status_partial(State(state): State<AppState>) -> Response {
    match load_overview(&state).await {
        Ok(overview) => render_template(StatusCode::OK, SyncTablePartialTemplate { overview }),
        Err(err) => err.into_response(),
    }
}

#[derive(Deserialize)]
struct ReportsPageQuery {
    status: Option<String>,
    cursor: Option<i64>,
}

struct ReportRowView {
    id: i64,
    status: String,
    subject_kind: &'static str,
    subject_target: String,
    reason_type: String,
    reason: Option<String>,
    reported_by: String,
    created_at: String,
}

impl From<AdminReport> for ReportRowView {
    fn from(r: AdminReport) -> Self {
        let (subject_kind, subject_target) = describe_subject(&r.report.content.subject);
        Self {
            id: r.report.id,
            status: r.status,
            subject_kind,
            subject_target,
            reason_type: r.report.content.reason_type,
            reason: r.report.content.reason,
            reported_by: r.report.reported_by,
            created_at: r.report.created_at,
        }
    }
}

fn describe_subject(subject: &Subject) -> (&'static str, String) {
    match subject {
        Subject::Repo { did } => ("账号", did.clone()),
        Subject::Record { uri, .. } => ("帖子/记录", uri.clone()),
        Subject::Conversation { did, convo_id } => ("会话", format!("{did} (convo:{convo_id})")),
        Subject::Message {
            did,
            convo_id,
            message_id,
        } => (
            "私信",
            format!("{did} (convo:{convo_id}, msg:{message_id})"),
        ),
    }
}

#[derive(Template)]
#[template(path = "admin/reports.html")]
struct ReportsTemplate<'a> {
    nav: &'static str,
    admin_handle: &'a str,
    status: &'static str,
    reports: Vec<ReportRowView>,
    next_cursor: Option<String>,
}

async fn reports_page(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    Query(query): Query<ReportsPageQuery>,
) -> Response {
    let status = query
        .status
        .as_deref()
        .map(Status::parse)
        .unwrap_or_default();
    match load_reports(&state, status, 50, query.cursor).await {
        Ok(page) => render_template(
            StatusCode::OK,
            ReportsTemplate {
                nav: "reports",
                admin_handle: &session.handle,
                status: status.as_str(),
                reports: page.reports.into_iter().map(ReportRowView::from).collect(),
                next_cursor: page.cursor,
            },
        ),
        Err(err) => err.into_response(),
    }
}

struct AuditRowView {
    id: i64,
    actor: String,
    action: String,
    target: String,
    report_id: Option<i64>,
    details_text: String,
    created_at: String,
}

impl From<AuditEntry> for AuditRowView {
    fn from(entry: AuditEntry) -> Self {
        let details_text = entry
            .details
            .map(|v| v.to_string())
            .unwrap_or_else(|| "—".to_string());
        Self {
            id: entry.id,
            actor: entry.actor,
            action: entry.action,
            target: entry.target,
            report_id: entry.report_id,
            details_text,
            created_at: entry.created_at,
        }
    }
}

struct ReportDetailView {
    id: i64,
    status: String,
    reported_by: String,
    created_at: String,
    subject_kind: &'static str,
    subject_target: String,
    subject_cid: Option<String>,
    reason_type: String,
    reason: Option<String>,
    resolved_by: Option<String>,
    resolved_at: Option<String>,
    resolution_note: Option<String>,
    is_post_subject: bool,
    can_label: bool,
    post_preview: Option<ReportedPostPreview>,
    active_labels: Vec<String>,
    audit_entries: Vec<AuditRowView>,
}

impl From<ReportDetail> for ReportDetailView {
    fn from(d: ReportDetail) -> Self {
        let (subject_kind, subject_target) = describe_subject(&d.report.report.content.subject);
        let subject_cid = match &d.report.report.content.subject {
            Subject::Record { cid, .. } => Some(cid.clone()),
            _ => None,
        };
        let is_post_subject = matches!(
            &d.report.report.content.subject,
            Subject::Record { uri, .. } if uri.contains("/app.bsky.feed.post/")
        );
        let can_label = matches!(
            &d.report.report.content.subject,
            Subject::Repo { .. } | Subject::Record { .. }
        );
        Self {
            id: d.report.report.id,
            status: d.report.status,
            reported_by: d.report.report.reported_by,
            created_at: d.report.report.created_at,
            subject_kind,
            subject_target,
            subject_cid,
            reason_type: d.report.report.content.reason_type,
            reason: d.report.report.content.reason,
            resolved_by: d.report.resolved_by,
            resolved_at: d.report.resolved_at,
            resolution_note: d.report.resolution_note,
            is_post_subject,
            can_label,
            post_preview: d.post_preview,
            active_labels: d.active_labels,
            audit_entries: d
                .audit_entries
                .into_iter()
                .map(AuditRowView::from)
                .collect(),
        }
    }
}

#[derive(Template)]
#[template(path = "admin/report_detail.html")]
struct ReportDetailTemplate<'a> {
    nav: &'static str,
    admin_handle: &'a str,
    detail: ReportDetailView,
    flash_ok: Option<String>,
    flash_error: Option<String>,
}

#[derive(Template)]
#[template(path = "admin/partials/report_detail_panel.html")]
struct ReportDetailPanelTemplate {
    detail: ReportDetailView,
    flash_ok: Option<String>,
    flash_error: Option<String>,
}

async fn report_detail_page(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    Path(id): Path<i64>,
) -> Response {
    match load_report_detail(&state, id).await {
        Ok(Some(detail)) => render_template(
            StatusCode::OK,
            ReportDetailTemplate {
                nav: "reports",
                admin_handle: &session.handle,
                detail: ReportDetailView::from(detail),
                flash_ok: None,
                flash_error: None,
            },
        ),
        Ok(None) => (StatusCode::NOT_FOUND, "Report not found").into_response(),
        Err(err) => err.into_response(),
    }
}

#[derive(Deserialize)]
struct ReportActionForm {
    action: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

async fn report_action_submit(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    Path(id): Path<i64>,
    headers: HeaderMap,
    Form(form): Form<ReportActionForm>,
) -> Response {
    let htmx = is_htmx(&headers);
    let existing = match load_report_detail(&state, id).await {
        Ok(Some(detail)) => detail,
        Ok(None) => return (StatusCode::NOT_FOUND, "Report not found").into_response(),
        Err(err) => return err.into_response(),
    };

    let note = form
        .note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let action_res: Result<Action, String> = match form.action.as_str() {
        "emitLabel" => {
            let label = form
                .label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "请选择要添加的标签".to_string());
            label.and_then(|label| match &existing.report.report.content.subject {
                Subject::Repo { did } => Ok(Action::EmitLabel {
                    target: did.clone(),
                    label: label.to_owned(),
                    cid: None,
                    report: ReportLink {
                        report_id: Some(id),
                        note,
                    },
                }),
                Subject::Record { uri, cid } => Ok(Action::EmitLabel {
                    target: uri.clone(),
                    label: label.to_owned(),
                    cid: Some(cid.clone()),
                    report: ReportLink {
                        report_id: Some(id),
                        note,
                    },
                }),
                _ => Err("该举报对象类型不支持直接加标签".to_string()),
            })
        }
        "negateLabel" => {
            let label = form
                .label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "请选择要移除的标签".to_string());
            label.and_then(|label| match &existing.report.report.content.subject {
                Subject::Repo { did } => Ok(Action::NegateLabel {
                    target: did.clone(),
                    label: label.to_owned(),
                    report: ReportLink {
                        report_id: Some(id),
                        note,
                    },
                }),
                Subject::Record { uri, .. } => Ok(Action::NegateLabel {
                    target: uri.clone(),
                    label: label.to_owned(),
                    report: ReportLink {
                        report_id: Some(id),
                        note,
                    },
                }),
                _ => Err("该举报对象类型不支持移除标签".to_string()),
            })
        }
        "takedownPost" => match &existing.report.report.content.subject {
            Subject::Record { uri, .. } => Ok(Action::TakedownPost {
                uri: uri.clone(),
                report: ReportLink {
                    report_id: Some(id),
                    note,
                },
            }),
            _ => Err("仅帖子举报支持下架操作".to_string()),
        },
        "dismissReport" => Ok(Action::DismissReport {
            report_id: id,
            note,
        }),
        _ => Err("未知操作类型".to_string()),
    };

    let exec_result = match action_res {
        Ok(action) => execute_action(&state, action, &session.did, &session.did)
            .await
            .map_err(|e| e.message),
        Err(msg) => Err(msg),
    };

    match exec_result {
        Ok(()) => {
            if htmx {
                match load_report_detail(&state, id).await {
                    Ok(Some(updated)) => render_template(
                        StatusCode::OK,
                        ReportDetailPanelTemplate {
                            detail: ReportDetailView::from(updated),
                            flash_ok: Some("操作已执行并记录审计日志".to_string()),
                            flash_error: None,
                        },
                    ),
                    Ok(None) => (StatusCode::NOT_FOUND, "Report not found").into_response(),
                    Err(err) => err.into_response(),
                }
            } else {
                Redirect::to(&format!("/admin/ui/reports/{id}")).into_response()
            }
        }
        Err(err_msg) => {
            let detail = load_report_detail(&state, id)
                .await
                .ok()
                .flatten()
                .unwrap_or(existing);
            let detail_view = ReportDetailView::from(detail);
            if htmx {
                render_template(
                    StatusCode::BAD_REQUEST,
                    ReportDetailPanelTemplate {
                        detail: detail_view,
                        flash_ok: None,
                        flash_error: Some(err_msg),
                    },
                )
            } else {
                render_template(
                    StatusCode::BAD_REQUEST,
                    ReportDetailTemplate {
                        nav: "reports",
                        admin_handle: &session.handle,
                        detail: detail_view,
                        flash_ok: None,
                        flash_error: Some(err_msg),
                    },
                )
            }
        }
    }
}

#[derive(Deserialize)]
struct AppealsPageQuery {
    status: Option<String>,
    cursor: Option<String>,
}

#[derive(Template)]
#[template(path = "admin/appeals.html")]
struct AppealsTemplate<'a> {
    nav: &'static str,
    admin_handle: &'a str,
    status: &'static str,
    appeals: Vec<AppealEntry>,
    next_cursor: Option<String>,
}

#[derive(Template)]
#[template(path = "admin/partials/appeal_row.html")]
struct AppealRowTemplate {
    appeal: AppealEntry,
    row_error: Option<String>,
}

async fn appeals_page(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    Query(query): Query<AppealsPageQuery>,
) -> Response {
    let status = match query.status.as_deref() {
        None => Some(AppealStatus::Pending),
        Some(raw) => AppealStatus::parse_opt(Some(raw)),
    };
    match load_appeals(&state, status, 50, query.cursor.as_deref()).await {
        Ok(page) => render_template(
            StatusCode::OK,
            AppealsTemplate {
                nav: "appeals",
                admin_handle: &session.handle,
                status: AppealStatus::as_str(status),
                appeals: page.appeals,
                next_cursor: page.cursor,
            },
        ),
        Err(err) => err.into_response(),
    }
}

#[derive(Deserialize)]
struct AppealResolveForm {
    approved: String,
    #[serde(default)]
    note: Option<String>,
}

async fn appeal_resolve_submit(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    Path(action_id): Path<i64>,
    headers: HeaderMap,
    Form(form): Form<AppealResolveForm>,
) -> Response {
    let htmx = is_htmx(&headers);
    let approved = match form.approved.trim() {
        "true" => true,
        "false" => false,
        _ => return (StatusCode::BAD_REQUEST, "Invalid approved value").into_response(),
    };
    let note = form
        .note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);

    let res = execute_action(
        &state,
        Action::ResolveAppeal {
            action_id,
            approved,
            note,
        },
        &session.did,
        &session.did,
    )
    .await;

    if !htmx {
        return match res {
            Ok(()) => Redirect::to("/admin/ui/appeals").into_response(),
            Err(err) => err.into_response(),
        };
    }

    let updated = state
        .db
        .read(move |conn| {
            use rusqlite::OptionalExtension;
            conn.query_row(
                "SELECT a.action_id, n.owner_did, n.target, a.reason, a.created_at, a.resolved_at, a.outcome
                 FROM moderation_inbox_appeals a
                 JOIN moderation_inbox_notices n ON n.id = a.notice_id
                 WHERE a.action_id = ?1",
                [action_id],
                |row| {
                    Ok(AppealEntry {
                        action_id: row.get(0)?,
                        owner_did: row.get(1)?,
                        subject: row.get(2)?,
                        reason: row.get(3)?,
                        created_at: row.get(4)?,
                        resolved_at: row.get(5)?,
                        outcome: row.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(XrpcError::from)
        })
        .await;

    match (res, updated) {
        (Ok(()), Ok(Some(appeal))) => render_template(
            StatusCode::OK,
            AppealRowTemplate {
                appeal,
                row_error: None,
            },
        ),
        (Err(err), Ok(Some(appeal))) => render_template(
            StatusCode::BAD_REQUEST,
            AppealRowTemplate {
                appeal,
                row_error: Some(err.message),
            },
        ),
        (Err(err), _) => err.into_response(),
        (Ok(()), Ok(None)) => (StatusCode::NOT_FOUND, "Appeal not found").into_response(),
        (Ok(()), Err(err)) => err.into_response(),
    }
}

#[derive(Deserialize)]
struct AuditPageQuery {
    limit: Option<usize>,
}

#[derive(Template)]
#[template(path = "admin/audit.html")]
struct AuditTemplate<'a> {
    nav: &'static str,
    admin_handle: &'a str,
    limit: usize,
    entries: Vec<AuditRowView>,
}

async fn audit_page(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    Query(query): Query<AuditPageQuery>,
) -> Response {
    let limit = query.limit.unwrap_or(50).clamp(1, 100);
    match load_audit(&state, limit).await {
        Ok(page) => render_template(
            StatusCode::OK,
            AuditTemplate {
                nav: "audit",
                admin_handle: &session.handle,
                limit,
                entries: page.audit.into_iter().map(AuditRowView::from).collect(),
            },
        ),
        Err(err) => err.into_response(),
    }
}

#[derive(Deserialize)]
struct SharePageQuery {
    days: Option<i64>,
}

#[derive(Template)]
#[template(path = "admin/share.html")]
struct ShareTemplate<'a> {
    nav: &'static str,
    admin_handle: &'a str,
    stats: ShareStats,
    card_per_view: String,
    scan_per_card: String,
    signup_per_scan: String,
}

fn format_ratio(r: Option<f64>) -> String {
    match r {
        Some(v) => format!("{:.2}%", v * 100.0),
        None => "—".to_string(),
    }
}

async fn share_page(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    Query(query): Query<SharePageQuery>,
) -> Response {
    match load_share_stats_for_days(&state, query.days).await {
        Ok(stats) => {
            let card_per_view = format_ratio(stats.funnel.card_per_view);
            let scan_per_card = format_ratio(stats.funnel.scan_per_card);
            let signup_per_scan = format_ratio(stats.funnel.signup_per_scan);
            render_template(
                StatusCode::OK,
                ShareTemplate {
                    nav: "share",
                    admin_handle: &session.handle,
                    stats,
                    card_per_view,
                    scan_per_card,
                    signup_per_scan,
                },
            )
        }
        Err(err) => err.into_response(),
    }
}

#[derive(Template)]
#[template(path = "admin/notices.html")]
struct NoticesTemplate<'a> {
    nav: &'static str,
    admin_handle: &'a str,
    flash_ok: Option<String>,
    flash_error: Option<String>,
    form_title: &'a str,
    form_level: &'a str,
    form_url: &'a str,
    form_body: &'a str,
    form_recipients: &'a str,
}

#[derive(Template)]
#[template(path = "admin/partials/notice_result.html")]
struct NoticeResultPartial {
    flash_ok: Option<String>,
    flash_error: Option<String>,
}

async fn notices_page(Extension(session): Extension<AdminSession>) -> Response {
    render_template(
        StatusCode::OK,
        NoticesTemplate {
            nav: "notices",
            admin_handle: &session.handle,
            flash_ok: None,
            flash_error: None,
            form_title: "",
            form_level: "info",
            form_url: "",
            form_body: "",
            form_recipients: "",
        },
    )
}

#[derive(Deserialize)]
struct NoticeForm {
    title: String,
    level: String,
    #[serde(default)]
    url: String,
    body: String,
    #[serde(default)]
    recipients: String,
    #[serde(default)]
    confirm_all: bool,
}

async fn notices_submit(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    headers: HeaderMap,
    Form(form): Form<NoticeForm>,
) -> Response {
    let htmx = is_htmx(&headers);
    let url = {
        let trimmed = form.url.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_owned())
        }
    };
    let recipients_list: Vec<String> = form
        .recipients
        .split([',', '\n', '\r'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect();
    // The dispatch API treats None as a broadcast. Never infer that intent
    // from an empty list, including input consisting only of delimiters.
    let result = if form.confirm_all && !form.recipients.trim().is_empty() {
        Err(XrpcError::bad_request(
            "已填写接收人，不能同时选择全站发送。请核对发送范围。",
        ))
    } else if !form.confirm_all && recipients_list.is_empty() {
        Err(XrpcError::bad_request(
            "请填写接收人 DID。如需发送给全部活跃用户，请单独勾选全站发送。",
        ))
    } else {
        let req = SystemNoticeRequest {
            title: form.title.clone(),
            body: form.body.clone(),
            level: form.level.clone(),
            url,
            recipients: (!form.confirm_all).then_some(recipients_list),
        };
        dispatch_system_notice(&state, req, &session.did).await
    };

    match result {
        Ok(sent) => {
            let msg = format!("系统通知已发送给 {sent} 位活跃用户，并写入审计日志。");
            if htmx {
                render_template(
                    StatusCode::OK,
                    NoticeResultPartial {
                        flash_ok: Some(msg),
                        flash_error: None,
                    },
                )
            } else {
                render_template(
                    StatusCode::OK,
                    NoticesTemplate {
                        nav: "notices",
                        admin_handle: &session.handle,
                        flash_ok: Some(msg),
                        flash_error: None,
                        form_title: "",
                        form_level: "info",
                        form_url: "",
                        form_body: "",
                        form_recipients: "",
                    },
                )
            }
        }
        Err(err) => {
            if htmx {
                render_template(
                    err.status,
                    NoticeResultPartial {
                        flash_ok: None,
                        flash_error: Some(err.message),
                    },
                )
            } else {
                render_template(
                    err.status,
                    NoticesTemplate {
                        nav: "notices",
                        admin_handle: &session.handle,
                        flash_ok: None,
                        flash_error: Some(err.message),
                        form_title: &form.title,
                        form_level: &form.level,
                        form_url: &form.url,
                        form_body: &form.body,
                        form_recipients: &form.recipients,
                    },
                )
            }
        }
    }
}

#[derive(Deserialize)]
struct InvitesPageQuery {
    status: Option<String>,
    did: Option<String>,
}

struct InviteRowView {
    id: String,
    prefix: String,
    status: &'static str,
    origin: &'static str,
    inviter_did: Option<String>,
    period: String,
    expires_at: String,
    used_by_did: Option<String>,
    revoked_by: Option<String>,
    revoke_reason: Option<String>,
    note: Option<String>,
}

impl From<AdminInviteRow> for InviteRowView {
    fn from(row: AdminInviteRow) -> Self {
        let status = match row.status {
            InviteStatus::Active => "active",
            InviteStatus::Used => "used",
            InviteStatus::Revoked => "revoked",
            InviteStatus::Expired => "expired",
        };
        let origin = match row.origin {
            InviteOrigin::Admin => "admin",
            InviteOrigin::User => "user",
        };
        Self {
            id: row.id,
            prefix: row.prefix,
            status,
            origin,
            inviter_did: row.inviter_did,
            period: row.period,
            expires_at: row.expires_at,
            used_by_did: row.used_by_did,
            revoked_by: row.revoked_by,
            revoke_reason: row.revoke_reason,
            note: row.note,
        }
    }
}

#[derive(Template)]
#[template(path = "admin/invites.html")]
struct InvitesTemplate<'a> {
    nav: &'static str,
    admin_handle: &'a str,
    status: &'static str,
    invites: Vec<InviteRowView>,
    issued_codes: Vec<AdminIssuedInvite>,
    flash_ok: Option<String>,
    flash_error: Option<String>,
}

#[derive(Template)]
#[template(path = "admin/partials/invites_panel.html")]
struct InvitesPanelTemplate {
    invites: Vec<InviteRowView>,
    issued_codes: Vec<AdminIssuedInvite>,
    flash_ok: Option<String>,
    flash_error: Option<String>,
}

fn invite_status_str(status: AdminListStatus) -> &'static str {
    match status {
        AdminListStatus::All => "all",
        AdminListStatus::Active => "active",
        AdminListStatus::Used => "used",
        AdminListStatus::Revoked => "revoked",
        AdminListStatus::Expired => "expired",
    }
}

async fn load_invite_rows(
    state: &AppState,
    status: AdminListStatus,
    did: Option<String>,
) -> Result<Vec<InviteRowView>, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        admin_list(
            &db,
            AdminListFilter {
                status,
                did,
                limit: 100,
            },
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map(|rows| rows.into_iter().map(InviteRowView::from).collect())
}

async fn invites_page(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    Query(query): Query<InvitesPageQuery>,
) -> Response {
    let status = query
        .status
        .as_deref()
        .and_then(|s| AdminListStatus::parse(s).ok())
        .unwrap_or(AdminListStatus::All);
    match load_invite_rows(&state, status, query.did).await {
        Ok(invites) => render_template(
            StatusCode::OK,
            InvitesTemplate {
                nav: "invites",
                admin_handle: &session.handle,
                status: invite_status_str(status),
                invites,
                issued_codes: vec![],
                flash_ok: None,
                flash_error: None,
            },
        ),
        Err(msg) => (StatusCode::INTERNAL_SERVER_ERROR, msg).into_response(),
    }
}

#[derive(Deserialize)]
struct InviteIssueForm {
    count: Option<usize>,
    ttl_days: Option<i64>,
    #[serde(default)]
    did: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

async fn invites_issue_submit(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    headers: HeaderMap,
    Form(form): Form<InviteIssueForm>,
) -> Response {
    let htmx = is_htmx(&headers);
    let cfg = state.config.clone();
    let actor_did = session.did.clone();
    let did = form
        .did
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let note = form
        .note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let count = form.count.unwrap_or(1);
    let ttl_days = form.ttl_days.unwrap_or(INVITE_TTL_DAYS);

    let issue_res = state
        .db
        .write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let issued = admin_issue_tx(
                &tx,
                &cfg,
                AdminIssueOptions {
                    did,
                    count,
                    ttl_days,
                    note,
                    actor: actor_did.clone(),
                },
            )
            .map_err(XrpcError::bad_request)?;

            let target = issued
                .inviter_did
                .clone()
                .unwrap_or_else(|| "admin".to_string());
            let details = json!({
                "count": issued.codes.len(),
                "period": issued.period,
                "expiresAt": issued.expires_at,
                "prefixes": issued.codes.iter().map(|c| c.prefix.as_str()).collect::<Vec<_>>(),
            })
            .to_string();
            let now = Utc::now().to_rfc3339();
            tx.execute(
                "INSERT INTO moderation_audit_log (actor, action, target, report_id, details_json, created_at)
                 VALUES (?1, 'inviteIssue', ?2, NULL, ?3, ?4)",
                params![actor_did, target, details, now],
            )?;

            tx.commit()?;
            Ok(issued)
        })
        .await;

    match issue_res {
        Ok(issued) => {
            let count_issued = issued.codes.len();
            let invites = load_invite_rows(&state, AdminListStatus::All, None)
                .await
                .unwrap_or_default();
            let flash_ok = Some(format!("已签发 {count_issued} 个邀请码。"));
            if htmx {
                render_template(
                    StatusCode::OK,
                    InvitesPanelTemplate {
                        invites,
                        issued_codes: issued.codes,
                        flash_ok,
                        flash_error: None,
                    },
                )
            } else {
                render_template(
                    StatusCode::OK,
                    InvitesTemplate {
                        nav: "invites",
                        admin_handle: &session.handle,
                        status: "all",
                        invites,
                        issued_codes: issued.codes,
                        flash_ok,
                        flash_error: None,
                    },
                )
            }
        }
        Err(err) => {
            let invites = load_invite_rows(&state, AdminListStatus::All, None)
                .await
                .unwrap_or_default();
            if htmx {
                render_template(
                    err.status,
                    InvitesPanelTemplate {
                        invites,
                        issued_codes: vec![],
                        flash_ok: None,
                        flash_error: Some(err.message),
                    },
                )
            } else {
                render_template(
                    err.status,
                    InvitesTemplate {
                        nav: "invites",
                        admin_handle: &session.handle,
                        status: "all",
                        invites,
                        issued_codes: vec![],
                        flash_ok: None,
                        flash_error: Some(err.message),
                    },
                )
            }
        }
    }
}

#[derive(Deserialize)]
struct InviteRevokeForm {
    id: String,
    #[serde(default)]
    reason: Option<String>,
}

async fn invites_revoke_submit(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
    Form(form): Form<InviteRevokeForm>,
) -> Response {
    let actor_did = session.did.clone();
    let invite_id = form.id.trim().to_owned();
    let target_id = invite_id.clone();
    let reason = form
        .reason
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let audit_reason = reason.clone();

    let revoke_res = state
        .db
        .write(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let revoked =
                admin_revoke_tx(&tx, AdminRevokeTarget::ById(invite_id), reason, &actor_did)
                    .map_err(XrpcError::bad_request)?;

            let details = json!({
                "revoked": revoked,
                "reason": audit_reason,
            })
            .to_string();
            let now = Utc::now().to_rfc3339();
            tx.execute(
                "INSERT INTO moderation_audit_log (actor, action, target, report_id, details_json, created_at)
                 VALUES (?1, 'inviteRevoke', ?2, NULL, ?3, ?4)",
                params![actor_did, target_id, details, now],
            )?;

            tx.commit()?;
            Ok(revoked)
        })
        .await;

    match revoke_res {
        Ok(_) => Redirect::to("/admin/ui/invites").into_response(),
        Err(err) => {
            let invites = load_invite_rows(&state, AdminListStatus::All, None)
                .await
                .unwrap_or_default();
            render_template(
                err.status,
                InvitesTemplate {
                    nav: "invites",
                    admin_handle: &session.handle,
                    status: "all",
                    invites,
                    issued_codes: vec![],
                    flash_ok: None,
                    flash_error: Some(err.message),
                },
            )
        }
    }
}

#[derive(Template)]
#[template(path = "admin/admins.html")]
struct AdminsTemplate<'a> {
    nav: &'static str,
    admin_handle: &'a str,
    admins: Vec<AdminEntry>,
}

async fn admins_page(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
) -> Response {
    match state
        .db
        .read(|conn| list_admins_conn(conn).map_err(XrpcError::from))
        .await
    {
        Ok(admins) => render_template(
            StatusCode::OK,
            AdminsTemplate {
                nav: "admins",
                admin_handle: &session.handle,
                admins,
            },
        ),
        Err(err) => err.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn vendored_htmx_matches_recorded_version_and_sha256() {
        assert!(HTMX_JS.contains(&format!("version:\"{HTMX_VERSION}\"")));
        let digest = hex::encode(Sha256::digest(HTMX_JS.as_bytes()));
        assert_eq!(digest, HTMX_SHA256);
    }
}
