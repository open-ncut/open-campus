CREATE TABLE IF NOT EXISTS mutes (
    user_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    subject_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    only_reposts INTEGER NOT NULL DEFAULT 0,
    only_quoteposts INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    PRIMARY KEY (user_did, subject_did)
);
CREATE INDEX IF NOT EXISTS idx_mutes_user_created ON mutes(user_did, created_at DESC, subject_did DESC);

CREATE TABLE IF NOT EXISTS blocks (
    uri TEXT PRIMARY KEY,
    rkey TEXT NOT NULL,
    blocker_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    blocked_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    UNIQUE(blocker_did, blocked_did)
);
CREATE INDEX IF NOT EXISTS idx_blocks_blocker ON blocks(blocker_did, created_at DESC, blocked_did DESC);
CREATE INDEX IF NOT EXISTS idx_blocks_blocked ON blocks(blocked_did);

CREATE TABLE IF NOT EXISTS moderation_reports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    reporter_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    subject_type TEXT NOT NULL,
    subject_did TEXT,
    subject_uri TEXT,
    subject_cid TEXT,
    reason_type TEXT NOT NULL,
    reason TEXT,
    mod_tool_json TEXT,
    status TEXT NOT NULL DEFAULT 'open',
    resolution_note TEXT,
    resolved_by TEXT,
    resolved_at TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_mod_reports_status_id ON moderation_reports(status, id DESC);

CREATE TABLE IF NOT EXISTS moderation_audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL,
    report_id INTEGER REFERENCES moderation_reports(id) ON DELETE SET NULL,
    details_json TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_mod_audit_created ON moderation_audit_log(id DESC);
