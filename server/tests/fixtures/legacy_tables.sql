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
