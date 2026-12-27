-- Allow rows that only have a login timestamp, and add last_login_at to
-- databases that already applied the initial token refresh migration.
DROP TABLE IF EXISTS user_token_refreshes_next;

CREATE TABLE user_token_refreshes_next (
    user_did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    refreshed_at INTEGER,
    last_login_at INTEGER
);

INSERT INTO user_token_refreshes_next (user_did, refreshed_at, last_login_at)
SELECT user_did, refreshed_at, NULL FROM user_token_refreshes;

DROP TABLE user_token_refreshes;
ALTER TABLE user_token_refreshes_next RENAME TO user_token_refreshes;

CREATE INDEX IF NOT EXISTS idx_user_token_refreshes_refreshed_at
    ON user_token_refreshes(refreshed_at DESC);

CREATE INDEX IF NOT EXISTS idx_user_token_refreshes_last_login_at
    ON user_token_refreshes(last_login_at DESC);
