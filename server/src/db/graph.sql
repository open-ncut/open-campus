CREATE TABLE actor_lists (
    uri TEXT PRIMARY KEY,
    owner_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    rkey TEXT NOT NULL,
    cid TEXT NOT NULL,
    record_json TEXT NOT NULL,
    indexed_at TEXT NOT NULL,
    purpose TEXT GENERATED ALWAYS AS (json_extract(record_json, '$.purpose')) NOT NULL,
    UNIQUE (owner_did, rkey)
);

CREATE TABLE list_items (
    uri TEXT PRIMARY KEY,
    owner_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    rkey TEXT NOT NULL,
    cid TEXT NOT NULL,
    record_json TEXT NOT NULL,
    indexed_at TEXT NOT NULL,
    list_uri TEXT GENERATED ALWAYS AS (json_extract(record_json, '$.list')) NOT NULL
        REFERENCES actor_lists(uri) ON DELETE CASCADE,
    subject_did TEXT GENERATED ALWAYS AS (json_extract(record_json, '$.subject')) NOT NULL
        REFERENCES users(did) ON DELETE CASCADE,
    UNIQUE (owner_did, rkey)
);
CREATE INDEX list_items_by_list_subject ON list_items(list_uri, subject_did, uri);
CREATE INDEX list_items_by_subject ON list_items(subject_did, list_uri);

CREATE TABLE list_blocks (
    uri TEXT PRIMARY KEY,
    owner_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    rkey TEXT NOT NULL,
    cid TEXT NOT NULL,
    record_json TEXT NOT NULL,
    indexed_at TEXT NOT NULL,
    list_uri TEXT GENERATED ALWAYS AS (json_extract(record_json, '$.subject')) NOT NULL
        REFERENCES actor_lists(uri) ON DELETE CASCADE,
    UNIQUE (owner_did, rkey)
);
CREATE INDEX list_blocks_by_list ON list_blocks(list_uri, owner_did);

CREATE TABLE reference_list_opt_outs (
    uri TEXT PRIMARY KEY,
    owner_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    rkey TEXT NOT NULL,
    cid TEXT NOT NULL,
    record_json TEXT NOT NULL,
    indexed_at TEXT NOT NULL,
    list_uri TEXT GENERATED ALWAYS AS (json_extract(record_json, '$.subject')) NOT NULL
        REFERENCES actor_lists(uri) ON DELETE CASCADE,
    UNIQUE (owner_did, rkey)
);
CREATE INDEX reference_list_opt_outs_by_list ON reference_list_opt_outs(list_uri, owner_did);

CREATE TABLE starter_packs (
    uri TEXT PRIMARY KEY,
    owner_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    rkey TEXT NOT NULL,
    cid TEXT NOT NULL,
    record_json TEXT NOT NULL,
    indexed_at TEXT NOT NULL,
    list_uri TEXT GENERATED ALWAYS AS (json_extract(record_json, '$.list')) NOT NULL,
    UNIQUE (owner_did, rkey)
);

CREATE TABLE starter_pack_joins (
    user_did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    starter_pack_uri TEXT NOT NULL REFERENCES starter_packs(uri) ON DELETE CASCADE,
    joined_at TEXT NOT NULL
);
CREATE INDEX starter_pack_joins_by_pack ON starter_pack_joins(starter_pack_uri, joined_at);

CREATE TABLE list_mutes (
    user_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    list_uri TEXT NOT NULL REFERENCES actor_lists(uri) ON DELETE CASCADE,
    PRIMARY KEY (user_did, list_uri)
);
CREATE INDEX list_mutes_by_list ON list_mutes(list_uri);

CREATE TABLE thread_mutes (
    user_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    root_uri TEXT NOT NULL REFERENCES posts(uri) ON UPDATE CASCADE ON DELETE CASCADE,
    PRIMARY KEY (user_did, root_uri)
);
CREATE INDEX thread_mutes_by_root ON thread_mutes(root_uri);

CREATE VIEW list_muted_actors AS
SELECT m.user_did, i.subject_did, m.list_uri
FROM list_mutes m
JOIN actor_lists l ON l.uri = m.list_uri AND l.purpose = 'app.bsky.graph.defs#modlist'
JOIN list_items i ON i.list_uri = l.uri
WHERE i.subject_did <> m.user_did;

CREATE VIEW list_blocked_actors AS
SELECT b.owner_did AS user_did, i.subject_did, b.list_uri
FROM list_blocks b
JOIN actor_lists l ON l.uri = b.list_uri AND l.purpose = 'app.bsky.graph.defs#modlist'
JOIN list_items i ON i.list_uri = l.uri
WHERE i.subject_did <> b.owner_did;
