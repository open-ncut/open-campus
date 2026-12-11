use crate::{
    admin::auth::AdminSession,
    state::AppState,
    xrpc::{
        misc::{AllSyncStatus, load_all_sync_status},
        moderation::{
            Action, AdminReport, AuditEntry, ReportDetail, ReportLink, ReportedPostPreview, Status,
            Subject, execute_action, load_report_detail, load_reports,
        },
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
use serde::Deserialize;

pub const HTMX_VERSION: &str = "2.0.4";
pub const HTMX_SHA256: &str = "e209dda5c8235479f3166defc7750e1dbcd5a5c1808b7792fc2e6733768fb447";
const HTMX_JS: &str = include_str!("assets/htmx.min.js");
const ADMIN_CSS: &str = include_str!("assets/admin.css");

pub(crate) fn static_routes() -> Router<AppState> {
    Router::new()
        .route("/admin/ui/static/htmx-2.0.4.min.js", get(serve_htmx))
        .route("/admin/ui/static/admin.css", get(serve_css))
}

pub(crate) fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/admin/ui", get(overview_page))
        .route("/admin/ui/", get(overview_page))
        .route("/admin/ui/sync/status", get(sync_status_partial))
        .route("/admin/ui/reports", get(reports_page))
        .route("/admin/ui/reports/{id}", get(report_detail_page))
        .route("/admin/ui/reports/{id}/action", post(report_action_submit))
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
    sync: AllSyncStatus,
}

#[derive(Template)]
#[template(path = "admin/partials/sync_table.html")]
struct SyncTablePartialTemplate {
    sync: AllSyncStatus,
}

async fn overview_page(
    State(state): State<AppState>,
    Extension(session): Extension<AdminSession>,
) -> Response {
    match load_all_sync_status(&state).await {
        Ok(sync) => render_template(
            StatusCode::OK,
            OverviewTemplate {
                nav: "overview",
                admin_handle: &session.handle,
                sync,
            },
        ),
        Err(err) => err.into_response(),
    }
}

async fn sync_status_partial(State(state): State<AppState>) -> Response {
    match load_all_sync_status(&state).await {
        Ok(sync) => render_template(StatusCode::OK, SyncTablePartialTemplate { sync }),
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
