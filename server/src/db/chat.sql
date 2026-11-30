CREATE TABLE chat_conversations (
    id TEXT PRIMARY KEY,
    direct_key TEXT UNIQUE,
    name TEXT,
    owner_did TEXT,
    created_at TEXT NOT NULL,
    locked INTEGER NOT NULL DEFAULT 0,
    CHECK ((direct_key IS NULL) = (owner_did IS NOT NULL))
);

-- Memberships retain the original identity when an account is deleted so its
-- peer can still read their own history with the absent account.
CREATE TABLE chat_members (
    convo_id TEXT NOT NULL REFERENCES chat_conversations(id) ON DELETE CASCADE,
    did TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('unstarted', 'request', 'accepted', 'left')),
    muted INTEGER NOT NULL DEFAULT 0,
    read_through INTEGER NOT NULL DEFAULT 0,
    visible_after INTEGER NOT NULL DEFAULT 0,
    added_by TEXT,
    PRIMARY KEY (convo_id, did)
);
CREATE INDEX chat_members_by_actor ON chat_members(did, status, convo_id);

CREATE TABLE chat_messages (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    convo_id TEXT NOT NULL REFERENCES chat_conversations(id) ON DELETE CASCADE,
    sender_did TEXT NOT NULL,
    body TEXT,
    sent_at TEXT NOT NULL,
    reply_to INTEGER REFERENCES chat_messages(seq),
    system_json TEXT,
    rev INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX chat_messages_by_convo ON chat_messages(convo_id, seq DESC);

CREATE TABLE chat_reactions (
    message_seq INTEGER NOT NULL REFERENCES chat_messages(seq) ON DELETE CASCADE,
    sender_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    value TEXT NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (message_seq, sender_did, value)
);

CREATE TABLE chat_events (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    convo_id TEXT NOT NULL REFERENCES chat_conversations(id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    message_seq INTEGER REFERENCES chat_messages(seq) ON DELETE CASCADE,
    detail TEXT
);
CREATE INDEX chat_events_by_convo ON chat_events(convo_id, seq DESC);

CREATE TABLE chat_event_receipts (
    viewer_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    event_seq INTEGER NOT NULL REFERENCES chat_events(seq) ON DELETE CASCADE,
    PRIMARY KEY (viewer_did, event_seq)
);
CREATE INDEX chat_event_receipts_by_event ON chat_event_receipts(event_seq);

CREATE TABLE chat_hidden_messages (
    message_seq INTEGER NOT NULL REFERENCES chat_messages(seq) ON DELETE CASCADE,
    viewer_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    rev INTEGER NOT NULL,
    PRIMARY KEY (message_seq, viewer_did)
);

CREATE TABLE chat_notification_preferences (
    did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    value TEXT NOT NULL
);

CREATE TABLE chat_deletion_requests (
    did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE
);

CREATE TABLE chat_join_links (
    convo_id TEXT PRIMARY KEY REFERENCES chat_conversations(id) ON DELETE CASCADE,
    code TEXT NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    join_rule TEXT NOT NULL,
    require_approval INTEGER NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE chat_join_requests (
    convo_id TEXT NOT NULL REFERENCES chat_conversations(id) ON DELETE CASCADE,
    did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    requested_at TEXT NOT NULL,
    is_read INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (convo_id, did)
);

CREATE TABLE chat_kicked_members (
    convo_id TEXT NOT NULL REFERENCES chat_conversations(id) ON DELETE CASCADE,
    did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    PRIMARY KEY (convo_id, did)
);
