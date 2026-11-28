PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS users (
    did TEXT PRIMARY KEY,
    handle TEXT NOT NULL UNIQUE,
    email TEXT UNIQUE,
    password_hash TEXT,
    display_name TEXT,
    description TEXT,
    avatar_url TEXT,
    banner_url TEXT,
    is_external INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_users_handle ON users(handle);

CREATE TABLE IF NOT EXISTS posts (
    uri TEXT PRIMARY KEY,
    rkey TEXT NOT NULL,
    cid TEXT NOT NULL,
    author_did TEXT NOT NULL,
    text TEXT NOT NULL,
    images_json TEXT NOT NULL DEFAULT '[]',
    facets_json TEXT,
    embed_json TEXT,
    reply_root_uri TEXT,
    reply_root_cid TEXT,
    reply_parent_uri TEXT,
    reply_parent_cid TEXT,
    source TEXT NOT NULL DEFAULT 'local',
    external_id TEXT UNIQUE,
    topic_id INTEGER,
    external_like_count INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    FOREIGN KEY (author_did) REFERENCES users(did) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_posts_created_at ON posts(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_posts_author_did ON posts(author_did, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_posts_reply_parent ON posts(reply_parent_uri, created_at ASC);
CREATE INDEX IF NOT EXISTS idx_posts_reply_root ON posts(reply_root_uri, created_at ASC);
CREATE INDEX IF NOT EXISTS idx_posts_source ON posts(source, created_at DESC);

CREATE TABLE IF NOT EXISTS likes (
    uri TEXT PRIMARY KEY,
    rkey TEXT NOT NULL,
    user_did TEXT NOT NULL,
    post_uri TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE(user_did, post_uri),
    FOREIGN KEY (user_did) REFERENCES users(did) ON DELETE CASCADE,
    FOREIGN KEY (post_uri) REFERENCES posts(uri) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_likes_post_uri ON likes(post_uri);
CREATE INDEX IF NOT EXISTS idx_likes_user_did ON likes(user_did, created_at DESC);

CREATE TABLE IF NOT EXISTS reposts (
    uri TEXT PRIMARY KEY,
    rkey TEXT NOT NULL,
    user_did TEXT NOT NULL,
    post_uri TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE(user_did, post_uri),
    FOREIGN KEY (user_did) REFERENCES users(did) ON DELETE CASCADE,
    FOREIGN KEY (post_uri) REFERENCES posts(uri) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_reposts_post_uri ON reposts(post_uri);
CREATE INDEX IF NOT EXISTS idx_reposts_user_did ON reposts(user_did, created_at DESC);

CREATE TABLE IF NOT EXISTS follows (
    uri TEXT PRIMARY KEY,
    rkey TEXT NOT NULL,
    follower_did TEXT NOT NULL,
    followee_did TEXT NOT NULL,
    created_at TEXT NOT NULL,
    UNIQUE(follower_did, followee_did),
    FOREIGN KEY (follower_did) REFERENCES users(did) ON DELETE CASCADE,
    FOREIGN KEY (followee_did) REFERENCES users(did) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_follows_follower ON follows(follower_did);
CREATE INDEX IF NOT EXISTS idx_follows_followee ON follows(followee_did);

CREATE TABLE IF NOT EXISTS blobs (
    cid TEXT PRIMARY KEY,
    mime_type TEXT NOT NULL,
    size INTEGER NOT NULL,
    file_path TEXT NOT NULL,
    uploader_did TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS user_preferences (
    user_did TEXT PRIMARY KEY,
    preferences_json TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY (user_did) REFERENCES users(did) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS notifications (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    recipient_did TEXT NOT NULL,
    author_did TEXT NOT NULL,
    reason TEXT NOT NULL,
    reason_subject TEXT,
    record_uri TEXT NOT NULL,
    record_cid TEXT NOT NULL,
    record_json TEXT NOT NULL,
    is_read INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL,
    FOREIGN KEY (recipient_did) REFERENCES users(did) ON DELETE CASCADE
);

CREATE INDEX IF NOT EXISTS idx_notifications_recipient ON notifications(recipient_did, created_at DESC);

CREATE TABLE IF NOT EXISTS sync_state (
    source TEXT PRIMARY KEY,
    last_post_id TEXT,
    posts_synced INTEGER NOT NULL DEFAULT 0,
    last_synced_at TEXT,
    last_error TEXT
);

CREATE TABLE IF NOT EXISTS revoked_tokens (
    jti TEXT PRIMARY KEY,
    exp INTEGER NOT NULL
);
