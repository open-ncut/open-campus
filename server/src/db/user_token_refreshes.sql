-- Latest token activity per user DID, stored as Unix seconds.
CREATE TABLE IF NOT EXISTS user_token_refreshes (
    user_did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    refreshed_at INTEGER,
    last_login_at INTEGER
);

CREATE INDEX IF NOT EXISTS idx_user_token_refreshes_refreshed_at
    ON user_token_refreshes(refreshed_at DESC);

CREATE INDEX IF NOT EXISTS idx_user_token_refreshes_last_login_at
    ON user_token_refreshes(last_login_at DESC);
