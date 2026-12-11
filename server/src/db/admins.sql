CREATE TABLE IF NOT EXISTS admins (
    did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    note TEXT,
    created_at TEXT NOT NULL,
    created_by TEXT
);
