-- posts has a TEXT primary key and a separate integer rowid used by FTS5.
CREATE VIRTUAL TABLE IF NOT EXISTS posts_fts USING fts5(
    text, content='posts', content_rowid='rowid', tokenize='trigram'
);

CREATE TRIGGER IF NOT EXISTS posts_fts_insert AFTER INSERT ON posts BEGIN
    INSERT INTO posts_fts(rowid, text) VALUES (new.rowid, new.text);
END;

-- Both writers enable recursive_triggers so INSERT OR REPLACE deletes old terms.
CREATE TRIGGER IF NOT EXISTS posts_fts_delete AFTER DELETE ON posts BEGIN
    INSERT INTO posts_fts(posts_fts, rowid, text) VALUES ('delete', old.rowid, old.text);
END;

CREATE TRIGGER IF NOT EXISTS posts_fts_update AFTER UPDATE OF text ON posts
WHEN old.text IS NOT new.text BEGIN
    INSERT INTO posts_fts(posts_fts, rowid, text) VALUES ('delete', old.rowid, old.text);
    INSERT INTO posts_fts(rowid, text) VALUES (new.rowid, new.text);
END;

INSERT INTO posts_fts(posts_fts) VALUES ('rebuild');
