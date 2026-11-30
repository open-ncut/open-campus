CREATE TABLE aux_records (
    author_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    collection TEXT NOT NULL,
    rkey TEXT NOT NULL,
    cid TEXT NOT NULL,
    record_json TEXT NOT NULL,
    PRIMARY KEY (author_did, collection, rkey)
);

CREATE TABLE post_records (
    uri TEXT PRIMARY KEY REFERENCES posts(uri) ON UPDATE CASCADE ON DELETE CASCADE,
    record_json TEXT NOT NULL,
    quote_uri TEXT,
    quote_cid TEXT
);
CREATE INDEX idx_post_records_quote ON post_records(quote_uri) WHERE quote_uri IS NOT NULL;

CREATE TABLE notification_settings (
    user_did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    preferences TEXT NOT NULL DEFAULT '{}',
    seen_at TEXT
);

CREATE TABLE activity_subscriptions (
    user_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    subject_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    post INTEGER NOT NULL,
    reply INTEGER NOT NULL,
    PRIMARY KEY (user_did, subject_did)
);
CREATE INDEX idx_activity_subscriptions_subject ON activity_subscriptions(subject_did);

ALTER TABLE likes ADD COLUMN cid TEXT;
ALTER TABLE likes ADD COLUMN record_json TEXT;
ALTER TABLE reposts ADD COLUMN cid TEXT;
ALTER TABLE reposts ADD COLUMN record_json TEXT;
ALTER TABLE follows ADD COLUMN cid TEXT;
ALTER TABLE follows ADD COLUMN record_json TEXT;

ALTER TABLE moderation_reports ADD COLUMN subject_convo_id TEXT;
ALTER TABLE moderation_reports ADD COLUMN subject_message_id TEXT;

CREATE TABLE feed_likes (
    uri TEXT PRIMARY KEY,
    rkey TEXT NOT NULL,
    user_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    feed_uri TEXT NOT NULL,
    created_at TEXT NOT NULL,
    cid TEXT NOT NULL,
    record_json TEXT NOT NULL,
    UNIQUE (user_did, feed_uri)
);
CREATE INDEX idx_feed_likes_uri ON feed_likes(feed_uri);
