use crate::config::Config;
use crate::xrpc::record_uri::valid_did;
use axum::{extract::Request, http::HeaderMap, middleware::Next, response::Response};
use std::{cell::RefCell, collections::HashSet, sync::Arc};

pub const MAX_ACCEPTED_LABELERS: usize = 20;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AcceptedLabelers {
    pub dids: Vec<String>,
}

tokio::task_local! {
    static ASYNC_ACCEPTED_LABELERS: Arc<AcceptedLabelers>;
}

thread_local! {
    static BLOCKING_ACCEPTED_LABELERS: RefCell<Option<Arc<AcceptedLabelers>>> =
        const { RefCell::new(None) };
}

pub fn parse_accept_labelers_headers(headers: &HeaderMap) -> AcceptedLabelers {
    let mut dids = Vec::new();
    let mut seen = HashSet::new();

    for value in headers.get_all("atproto-accept-labelers") {
        let Ok(raw) = value.to_str() else {
            continue;
        };
        for entry in raw.split(',') {
            let did = entry.split(';').next().unwrap_or("").trim();
            if did.is_empty() || !valid_did(did) {
                continue;
            }
            if seen.insert(did.to_owned()) {
                dids.push(did.to_owned());
                if dids.len() >= MAX_ACCEPTED_LABELERS {
                    return AcceptedLabelers { dids };
                }
            }
        }
    }

    AcceptedLabelers { dids }
}

pub(crate) async fn accept_labelers_middleware(req: Request, next: Next) -> Response {
    let accepted = Arc::new(parse_accept_labelers_headers(req.headers()));
    ASYNC_ACCEPTED_LABELERS.scope(accepted, next.run(req)).await
}

pub(crate) fn current_accepted_labelers() -> Arc<AcceptedLabelers> {
    if let Some(found) = BLOCKING_ACCEPTED_LABELERS.with(|cell| cell.borrow().clone()) {
        return found;
    }
    ASYNC_ACCEPTED_LABELERS
        .try_with(Arc::clone)
        .unwrap_or_else(|_| Arc::new(AcceptedLabelers::default()))
}

struct BlockingScopeGuard {
    previous: Option<Arc<AcceptedLabelers>>,
}

impl Drop for BlockingScopeGuard {
    fn drop(&mut self) {
        BLOCKING_ACCEPTED_LABELERS.with(|cell| {
            *cell.borrow_mut() = self.previous.take();
        });
    }
}

pub(crate) fn scope_blocking_accepted_labelers<R>(
    accepted: Arc<AcceptedLabelers>,
    f: impl FnOnce() -> R,
) -> R {
    let previous = BLOCKING_ACCEPTED_LABELERS.with(|cell| cell.borrow_mut().replace(accepted));
    let _guard = BlockingScopeGuard { previous };
    f()
}

pub(crate) fn effective_labeler_dids(cfg: &Config) -> Vec<String> {
    let mut out = vec![cfg.labeler_did()];
    let accepted = current_accepted_labelers();
    for did in &accepted.dids {
        if !out.iter().any(|existing| existing == did) {
            out.push(did.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn parses_comma_separated_redacted_repeated_and_deduped_headers() {
        let mut headers = HeaderMap::new();
        headers.append(
            "atproto-accept-labelers",
            HeaderValue::from_static(
                "did:plc:alpha123;redact, did:web:labeler.campus.edu , not-a-did, did:plc:alpha123",
            ),
        );
        headers.append(
            "atproto-accept-labelers",
            HeaderValue::from_static("did:plc:beta456;foo=bar, did:web:labeler.campus.edu;redact"),
        );

        let parsed = parse_accept_labelers_headers(&headers);
        assert_eq!(
            parsed.dids,
            vec![
                "did:plc:alpha123",
                "did:web:labeler.campus.edu",
                "did:plc:beta456",
            ]
        );
    }

    #[test]
    fn caps_accepted_labelers_at_max() {
        let mut headers = HeaderMap::new();
        let raw = (0..30)
            .map(|i| format!("did:plc:labeler{i:02}"))
            .collect::<Vec<_>>()
            .join(", ");
        headers.insert(
            "atproto-accept-labelers",
            HeaderValue::from_str(&raw).unwrap(),
        );

        let parsed = parse_accept_labelers_headers(&headers);
        assert_eq!(parsed.dids.len(), MAX_ACCEPTED_LABELERS);
        assert_eq!(parsed.dids[0], "did:plc:labeler00");
        assert_eq!(parsed.dids[MAX_ACCEPTED_LABELERS - 1], "did:plc:labeler19");
    }
}
