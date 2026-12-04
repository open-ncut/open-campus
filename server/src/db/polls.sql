-- Native polls. The poll definition lives in post_records.record_json;
-- polls exists for close state, quota queries and vote aggregation.

CREATE TABLE polls (
    uri TEXT PRIMARY KEY REFERENCES posts(uri) ON DELETE CASCADE,
    closes_at TEXT NOT NULL,
    ended_at TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX idx_polls_closes ON polls(closes_at);
CREATE INDEX idx_polls_created ON polls(created_at);

CREATE TABLE poll_votes (
    poll_uri TEXT NOT NULL REFERENCES polls(uri) ON DELETE CASCADE,
    voter_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    option_index INTEGER NOT NULL CHECK (option_index BETWEEN 0 AND 3),
    created_at TEXT NOT NULL,
    PRIMARY KEY (poll_uri, voter_did)
);

CREATE INDEX idx_poll_votes_counts ON poll_votes(poll_uri, option_index);
