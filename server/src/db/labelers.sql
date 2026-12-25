CREATE TABLE IF NOT EXISTS trusted_labelers (
    did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    note TEXT,
    created_at TEXT NOT NULL,
    created_by TEXT
);

CREATE TABLE IF NOT EXISTS labeler_audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    action TEXT NOT NULL,
    labeler_did TEXT NOT NULL,
    target TEXT,
    label TEXT,
    actor TEXT NOT NULL,
    details_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL
);
