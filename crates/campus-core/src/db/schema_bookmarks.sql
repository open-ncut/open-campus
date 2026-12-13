-- Keep the strong reference when a bookmarked post is deleted.
CREATE TABLE IF NOT EXISTS bookmarks (
    user_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    post_uri TEXT NOT NULL,
    post_cid TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (user_did, post_uri)
);

CREATE INDEX IF NOT EXISTS idx_bookmarks_user_created
    ON bookmarks(user_did, created_at DESC, post_uri DESC);
CREATE INDEX IF NOT EXISTS idx_bookmarks_post_uri ON bookmarks(post_uri);
