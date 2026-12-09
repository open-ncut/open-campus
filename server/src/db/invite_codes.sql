CREATE TABLE IF NOT EXISTS invite_codes (
    id TEXT PRIMARY KEY,
    code_hash TEXT NOT NULL UNIQUE,
    code_prefix TEXT NOT NULL,
    inviter_did TEXT REFERENCES users(did) ON DELETE SET NULL,
    period TEXT NOT NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    used_at TEXT,
    used_by_did TEXT REFERENCES users(did) ON DELETE SET NULL,
    revoked_at TEXT,
    admin_issued INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX IF NOT EXISTS idx_invite_codes_inviter_period
    ON invite_codes(inviter_did, period);
