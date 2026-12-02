# Server architecture

This document records the boundaries that the refactor is moving toward. It is
intentionally short; update it when a boundary changes.

## Dependency direction

```text
xrpc/routes -> xrpc handlers -> views/domain -> db -> core
```

Rules:

- `core/` owns protocol/boundary primitives: CIDs and the application error
  shape. It must not depend on `xrpc/`.
- `xrpc/routes/` only composes routers. It does not contain handlers.
- `xrpc/` handlers use `Db::read` / `Db::write`; they do not call
  `with_conn`/`with_conn_mut` directly.
- `db/` owns SQLite access and does not depend on `xrpc/`. Errors are
  `AppError`/`AppResult` from `core::error`.
- `core::error` owns the public error shape and its single HTTP mapping. XRPC
  code re-exports it as `XrpcError` for compatibility.
- `views/` reads rows and builds views. It should not grow new route logic.
- `plc` uses `PlcResult` for crypto/identity failures; callers convert at the
  boundary. New domain modules should define their own error type rather than
  returning bare `String`.

## Route ownership

| Router | NSIDs |
| --- | --- |
| `xrpc/routes/admin.rs` | `/admin/*`, rate-limited write endpoints |
| `xrpc/routes/identity.rs` | `com.atproto.server.*`, `com.atproto.identity.*`, `org.openncut.migration.*`, PLC/DID well-known |
| `xrpc/routes/repo.rs` | `com.atproto.repo.*`, `com.atproto.sync.getBlob`, repo CAR |
| `xrpc/routes/actor.rs` | `app.bsky.actor.*`, suggested users |
| `xrpc/routes/feed.rs` | `app.bsky.feed.*`, graph, bookmarks, trends, search |
| `xrpc/routes/misc.rs` | health, Atom feeds, blobs, labeler/age assurance stubs |

Sub-routers that need `AppState` for middleware (video, moderation inbox,
notifications, chat, drafts, account) are still composed directly in
`xrpc::build_router`.

## Next boundaries

These are deliberately not part of this pass:

1. Extract a shared `core` crate for IDs, records, CIDs, and config shared with
   `campus-sync`.
2. Give `store` sole ownership of schema and migrations; make sync `Require`
   the server's version instead of running its own migration path.
3. Replace remaining `serde_json::Value` view construction with typed views.
   `FeedGeneratorView`, `ProfileView`, and `PostView` are converted; the
   remaining `Value` paths are embed/quote composition and the thread builders.
4. Move long ingress transactions to an outbox/consumer boundary.
