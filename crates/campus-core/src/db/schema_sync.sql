-- Shared sync & media caching tables across open-campus-server and campus-sync.
CREATE TABLE IF NOT EXISTS sync_state (
    source TEXT PRIMARY KEY,
    last_post_id TEXT,
    posts_synced INTEGER NOT NULL DEFAULT 0,
    last_synced_at TEXT,
    last_error TEXT
);

CREATE TABLE IF NOT EXISTS sync_migrations (
    name TEXT PRIMARY KEY
);

CREATE TABLE IF NOT EXISTS sync_sources (
    source_key TEXT PRIMARY KEY,
    driver TEXT NOT NULL,
    school_id INTEGER NOT NULL,
    school_name TEXT NOT NULL,
    display_name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    feed_rkey TEXT NOT NULL UNIQUE,
    avatar_cid TEXT,
    enabled INTEGER NOT NULL DEFAULT 1,
    pinned INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS media_cache (
    url TEXT PRIMARY KEY,
    cid TEXT NOT NULL REFERENCES blobs(cid) ON DELETE CASCADE,
    mime_type TEXT NOT NULL,
    size INTEGER NOT NULL,
    width INTEGER,
    height INTEGER,
    downloaded_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS media_failures (
    url TEXT PRIMARY KEY,
    source_key TEXT,
    error TEXT NOT NULL,
    permanent INTEGER NOT NULL DEFAULT 0,
    attempts INTEGER NOT NULL DEFAULT 1,
    first_seen_at TEXT NOT NULL,
    last_tried_at TEXT NOT NULL,
    retry_after TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_media_failures_retry ON media_failures(retry_after);
CREATE INDEX IF NOT EXISTS idx_media_failures_source ON media_failures(source_key, retry_after);

CREATE TABLE IF NOT EXISTS sync_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source_key TEXT NOT NULL,
    started_at TEXT NOT NULL,
    finished_at TEXT NOT NULL,
    posts_fetched INTEGER NOT NULL DEFAULT 0,
    posts_upserted INTEGER NOT NULL DEFAULT 0,
    comments_upserted INTEGER NOT NULL DEFAULT 0,
    media_downloaded INTEGER NOT NULL DEFAULT 0,
    media_cached INTEGER NOT NULL DEFAULT 0,
    media_failed INTEGER NOT NULL DEFAULT 0,
    media_cooldown INTEGER NOT NULL DEFAULT 0,
    bytes_downloaded INTEGER NOT NULL DEFAULT 0,
    warnings_json TEXT,
    status TEXT NOT NULL,
    error TEXT
);

CREATE INDEX IF NOT EXISTS idx_sync_runs_source ON sync_runs(source_key, id DESC);
