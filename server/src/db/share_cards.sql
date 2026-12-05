CREATE TABLE IF NOT EXISTS share_cards (
    id TEXT PRIMARY KEY,
    post_uri TEXT NOT NULL,
    author_did TEXT NOT NULL,
    card_variant TEXT NOT NULL DEFAULT 'post',
    source TEXT,
    created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_share_cards_post_uri
    ON share_cards(post_uri, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_share_cards_author
    ON share_cards(author_did, created_at DESC);

CREATE TABLE IF NOT EXISTS share_scans (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    card_id TEXT NOT NULL REFERENCES share_cards(id) ON DELETE CASCADE,
    day TEXT NOT NULL,
    ip_hash TEXT NOT NULL,
    created_at TEXT NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_share_scans_unique
    ON share_scans(card_id, day, ip_hash);

CREATE TABLE IF NOT EXISTS share_conversions (
    card_id TEXT NOT NULL REFERENCES share_cards(id) ON DELETE CASCADE,
    user_did TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (card_id, user_did)
);

CREATE TABLE IF NOT EXISTS post_views (
    post_uri TEXT NOT NULL,
    day TEXT NOT NULL,
    ip_hash TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (post_uri, day, ip_hash)
);
