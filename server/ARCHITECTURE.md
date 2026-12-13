# Server architecture

This document records the boundaries that the refactor is moving toward. It is
intentionally short; update it when a boundary changes.

## Dependency direction

```text
xrpc/routes -> xrpc handlers -> views/domain -> db -> core -> campus-core
```

Rules:

- `crates/campus-core` is the shared foundation crate used by both
  `open-campus-server` and `campus-sync` (CIDs, PLC crypto/identity, labels,
  tags, feed definitions, and base/bookmarks SQLite schema). It has zero HTTP
  or networking dependencies.
- `core/` owns server-local boundary primitives (`core::error` for `AppError` /
  `AppResult` and its single HTTP mapping, re-exported as `XrpcError` in XRPC
  code, plus `core::cid` re-exporting `campus_core::cid`). It must not depend on
  `xrpc/`.
- `xrpc/routes/` only composes routers. It does not contain handlers.
- `xrpc/` handlers use `Db::read` / `Db::write`; they do not call
  `with_conn`/`with_conn_mut` directly.
- `db/` owns SQLite access and does not depend on `xrpc/`.
- `views/` reads rows and builds views. It should not grow new route logic.

## Route ownership

| Router | NSIDs / Surfaces |
| --- | --- |
| `xrpc/routes/mod.rs` + `admin::ui_routes` | `/admin/ui/*`, public `share` & `invite` read endpoints, top-level router composition |
| `xrpc/routes/admin.rs` | `/admin/*`, rate-limited writes (`repo`, `bookmark`, `graph`, `moderation`, `poll`, `share`, `translate`, `invite`), session & invite-probe limiters |
| `xrpc/routes/identity.rs` | `com.atproto.server.*`, `com.atproto.identity.*`, `org.openncut.migration.*`, PLC/DID well-known |
| `xrpc/routes/repo.rs` | `com.atproto.repo.*`, `com.atproto.sync.getBlob`, repo CAR |
| `xrpc/routes/actor.rs` | `app.bsky.actor.*`, suggested users |
| `xrpc/routes/feed.rs` | `app.bsky.feed.*`, graph, bookmarks, trends, search |
| `xrpc/routes/misc.rs` | health, blobs, labeler/age assurance stubs |

Sub-routers that need `AppState` for middleware (video, moderation inbox,
notifications, chat, drafts, account) are still composed directly in
`xrpc::build_router`.

## Next boundaries

These are deliberately not part of this pass:

1. Give `store` sole ownership of schema and migrations; make sync `Require`
   the server's version instead of running its own migration path.
2. Replace remaining `serde_json::Value` view construction with typed views.
   `FeedGeneratorView`, `ProfileView`, and `PostView` are converted; the
   remaining `Value` paths are embed/quote composition and the thread builders.
3. Move long ingress transactions to an outbox/consumer boundary.
