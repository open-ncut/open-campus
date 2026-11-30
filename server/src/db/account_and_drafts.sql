ALTER TABLE users ADD COLUMN email_auth_factor INTEGER NOT NULL DEFAULT 0;

CREATE TABLE account_email_tokens (
    user_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    purpose TEXT NOT NULL,
    email TEXT NOT NULL,
    token_hash BLOB NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    PRIMARY KEY (user_did, purpose),
    UNIQUE (purpose, token_hash)
);

-- Deletion retains the session version so a deleted DID's tokens remain invalid.
CREATE TABLE account_session_versions (
    user_did TEXT PRIMARY KEY,
    version INTEGER NOT NULL
);

CREATE TABLE drafts (
    user_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    id TEXT NOT NULL,
    draft_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (user_did, id)
);
CREATE INDEX drafts_by_updated_at ON drafts(user_did, updated_at DESC, id DESC);
