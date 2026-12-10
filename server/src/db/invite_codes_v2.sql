CREATE INDEX IF NOT EXISTS idx_invite_codes_inviter_created
    ON invite_codes(inviter_did, created_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS invite_audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    action TEXT NOT NULL,
    invite_id TEXT NOT NULL,
    actor_type TEXT NOT NULL,
    actor_id TEXT,
    target_did TEXT,
    reason TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_invite_audit_invite
    ON invite_audit_log(invite_id, id DESC);

CREATE INDEX IF NOT EXISTS idx_invite_audit_created
    ON invite_audit_log(created_at DESC, id DESC);
