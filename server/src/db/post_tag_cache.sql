-- NULL is pending/failed. A successfully classified post can have zero labels ("[]").
CREATE TABLE IF NOT EXISTS post_tag_cache (
    post_uri TEXT PRIMARY KEY REFERENCES posts(uri) ON DELETE CASCADE ON UPDATE CASCADE,
    text_hash TEXT NOT NULL,
    config_hash TEXT NOT NULL,
    tags_json TEXT,
    hide_discover INTEGER CHECK (hide_discover IN (0, 1)),
    retry_after INTEGER NOT NULL,
    CHECK ((tags_json IS NULL) = (hide_discover IS NULL))
);
