CREATE TABLE IF NOT EXISTS trusted_verifiers (
    did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    note TEXT,
    created_at TEXT NOT NULL,
    created_by TEXT
);

CREATE TABLE IF NOT EXISTS verification_audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    action TEXT NOT NULL,
    issuer_did TEXT NOT NULL,
    subject_did TEXT,
    uri TEXT,
    app_password_id TEXT,
    details_json TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL
);
