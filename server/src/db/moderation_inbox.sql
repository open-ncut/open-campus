CREATE TABLE moderation_inbox_settings (
    did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    reports_seen_at TEXT,
    subjects_seen_at TEXT,
    account_seen_at TEXT,
    reports_enabled INTEGER NOT NULL DEFAULT 1 CHECK (reports_enabled IN (0, 1)),
    labels_enabled INTEGER NOT NULL DEFAULT 1 CHECK (labels_enabled IN (0, 1)),
    account_enabled INTEGER NOT NULL DEFAULT 1 CHECK (account_enabled IN (0, 1))
);

CREATE TABLE moderation_inbox_standing (
    did TEXT PRIMARY KEY REFERENCES users(did) ON DELETE CASCADE,
    standing TEXT NOT NULL CHECK (standing IN ('good', 'warning', 'atRisk')),
    updated_at TEXT NOT NULL
);

CREATE TABLE moderation_inbox_notices (
    id INTEGER PRIMARY KEY,
    owner_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    target TEXT NOT NULL UNIQUE,
    cid TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);
CREATE INDEX idx_mod_notices_owner_updated ON moderation_inbox_notices(owner_did, julianday(updated_at), id);

CREATE TABLE moderation_inbox_actions (
    id INTEGER PRIMARY KEY REFERENCES moderation_audit_log(id) ON DELETE CASCADE,
    notice_id INTEGER NOT NULL REFERENCES moderation_inbox_notices(id) ON DELETE CASCADE,
    action TEXT NOT NULL CHECK (action IN ('labelApplied', 'labelRemoved', 'contentRemoved', 'contentRestored')),
    label TEXT,
    created_at TEXT NOT NULL,
    reversed_at TEXT
);
CREATE INDEX idx_mod_actions_notice ON moderation_inbox_actions(notice_id, id DESC);

CREATE TABLE moderation_inbox_appeals (
    action_id INTEGER PRIMARY KEY REFERENCES moderation_inbox_actions(id) ON DELETE CASCADE,
    notice_id INTEGER NOT NULL REFERENCES moderation_inbox_notices(id) ON DELETE CASCADE,
    reason TEXT NOT NULL,
    created_at TEXT NOT NULL,
    resolved_at TEXT,
    outcome TEXT CHECK (outcome IN ('approved', 'denied')),
    CHECK ((resolved_at IS NULL) = (outcome IS NULL))
);
CREATE UNIQUE INDEX idx_mod_appeals_pending ON moderation_inbox_appeals(notice_id) WHERE resolved_at IS NULL;

-- Released only on a successful moderation appeal. Restore the subject's record and
-- attachments, without recreating other accounts' independent engagement records.
CREATE TABLE moderation_inbox_removed_posts (
    uri TEXT PRIMARY KEY,
    owner_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    post_json TEXT NOT NULL,
    record_json TEXT,
    quote_uri TEXT,
    quote_cid TEXT
);

CREATE TABLE moderation_inbox_events (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    owner_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    section TEXT NOT NULL CHECK (section IN ('reports', 'subjects', 'accountStatus')),
    reason TEXT NOT NULL,
    target_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    notice_id INTEGER REFERENCES moderation_inbox_notices(id) ON DELETE CASCADE,
    report_id INTEGER REFERENCES moderation_reports(id) ON DELETE CASCADE
);
CREATE INDEX idx_mod_events_owner ON moderation_inbox_events(owner_did, id DESC);
CREATE INDEX idx_mod_events_notice_reason ON moderation_inbox_events(notice_id, reason, created_at);
CREATE INDEX idx_mod_audit_report ON moderation_audit_log(report_id, id DESC) WHERE report_id IS NOT NULL;
CREATE INDEX idx_mod_reports_reporter_updated ON moderation_reports(reporter_did, julianday(COALESCE(resolved_at, created_at)), id);
CREATE INDEX idx_mod_reports_subject_uri ON moderation_reports(subject_uri) WHERE subject_type = 'strongRef';
CREATE INDEX idx_mod_reports_subject_did ON moderation_reports(subject_did) WHERE subject_type = 'repoRef';

-- Historical enforcement is visible where the original local subject can be identified.
-- A legacy post removed without a retained CID cannot form a strong reference.
INSERT INTO moderation_inbox_notices(owner_did, target, cid, created_at, updated_at)
SELECT u.did, a.target, COALESCE(p.cid, max(CASE WHEN r.subject_uri = a.target THEN r.subject_cid END), max(json_extract(a.details_json, '$.cid'))),
       min(a.created_at), max(a.created_at)
FROM moderation_audit_log a
JOIN users u ON u.did = CASE WHEN a.target LIKE 'at://%/%'
    THEN substr(a.target, 6, instr(substr(a.target, 6), '/') - 1) ELSE a.target END
LEFT JOIN posts p ON p.uri = a.target
LEFT JOIN moderation_reports r ON r.id = a.report_id
WHERE a.action IN ('emitLabel', 'negateLabel', 'takedownPost') AND u.account_type != 'anonymous_mirror'
GROUP BY u.did, a.target
HAVING a.target = u.did OR COALESCE(p.cid, max(CASE WHEN r.subject_uri = a.target THEN r.subject_cid END), max(json_extract(a.details_json, '$.cid'))) IS NOT NULL;

INSERT INTO moderation_inbox_actions(id, notice_id, action, label, created_at, reversed_at)
SELECT a.id, n.id,
       CASE a.action WHEN 'emitLabel' THEN 'labelApplied' WHEN 'negateLabel' THEN 'labelRemoved' ELSE 'contentRemoved' END,
       json_extract(a.details_json, '$.label'), a.created_at,
       CASE WHEN a.action = 'emitLabel' THEN (
           SELECT next.created_at FROM moderation_audit_log next
           WHERE next.id > a.id AND next.target = a.target AND next.action = 'negateLabel'
             AND json_extract(next.details_json, '$.label') = json_extract(a.details_json, '$.label')
           ORDER BY next.id LIMIT 1
       ) END
FROM moderation_audit_log a JOIN moderation_inbox_notices n ON n.target = a.target
WHERE a.action IN ('emitLabel', 'negateLabel', 'takedownPost');

INSERT INTO moderation_inbox_events(owner_did, section, reason, target_json, created_at, report_id, notice_id)
SELECT owner_did, section, reason, target_json, created_at, report_id, notice_id FROM (
    SELECT reporter_did AS owner_did, 'reports' AS section, 'reportResolved' AS reason,
           json_object('$type', 'tools.ozone.inbox.defs#reportRef', 'reportId', id, 'status', 'resolved') AS target_json,
           resolved_at AS created_at, id AS report_id, NULL AS notice_id, id AS source_id
    FROM moderation_reports WHERE resolved_at IS NOT NULL
    UNION ALL
    SELECT n.owner_did, 'subjects', CASE a.action WHEN 'labelRemoved' THEN 'actionReversed' ELSE 'actionTaken' END,
           json_object('$type', 'tools.ozone.inbox.defs#subjectRef', 'subject',
               json(CASE WHEN n.cid IS NULL THEN json_object('$type', 'com.atproto.admin.defs#repoRef', 'did', n.target)
                    ELSE json_object('$type', 'com.atproto.repo.strongRef', 'uri', n.target, 'cid', n.cid) END),
               'actionId', a.id, 'actionType', a.action),
           a.created_at, NULL, n.id, a.id
    FROM moderation_inbox_actions a JOIN moderation_inbox_notices n ON n.id = a.notice_id
) ORDER BY julianday(created_at), section, source_id;

CREATE TABLE chat_push_events (
    event_seq INTEGER PRIMARY KEY,
    recipient_did TEXT NOT NULL,
    actor_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    reason TEXT NOT NULL CHECK (reason IN ('chat-reaction', 'chat-added-to-group', 'chat-removed-from-group', 'chat-join-request-rejected')),
    request_channel INTEGER NOT NULL CHECK (request_channel IN (0, 1)),
    CHECK (recipient_did != actor_did),
    FOREIGN KEY (recipient_did, event_seq) REFERENCES chat_event_receipts(viewer_did, event_seq) ON DELETE CASCADE
);
CREATE INDEX chat_push_events_by_recipient ON chat_push_events(recipient_did, event_seq);
CREATE INDEX chat_push_events_by_actor ON chat_push_events(actor_did);

-- Preserve deliveries from version 8, including their current leases. The new
-- sources can be added now that their target tables exist.
CREATE TABLE push_deliveries_v9 (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id INTEGER NOT NULL REFERENCES push_devices(id) ON DELETE CASCADE,
    notification_id INTEGER REFERENCES notifications(id) ON DELETE CASCADE,
    message_seq INTEGER REFERENCES chat_messages(seq) ON DELETE CASCADE,
    moderation_event_id INTEGER REFERENCES moderation_inbox_events(id) ON DELETE CASCADE,
    chat_event_seq INTEGER REFERENCES chat_push_events(event_seq) ON DELETE CASCADE,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    ready_at INTEGER NOT NULL DEFAULT (unixepoch()),
    attempts INTEGER NOT NULL DEFAULT 0,
    lease TEXT,
    lease_generation INTEGER,
    CHECK ((notification_id IS NOT NULL) + (message_seq IS NOT NULL) + (moderation_event_id IS NOT NULL) + (chat_event_seq IS NOT NULL) = 1),
    UNIQUE (device_id, notification_id),
    UNIQUE (device_id, message_seq),
    UNIQUE (device_id, moderation_event_id),
    UNIQUE (device_id, chat_event_seq)
);

INSERT INTO push_deliveries_v9(id, device_id, notification_id, message_seq, created_at, ready_at, attempts, lease, lease_generation)
SELECT id, device_id, notification_id, message_seq, created_at, ready_at, attempts, lease, lease_generation FROM push_deliveries;
INSERT INTO sqlite_sequence(name, seq)
SELECT 'push_deliveries_v9', seq FROM sqlite_sequence WHERE name = 'push_deliveries'
AND NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'push_deliveries_v9');
UPDATE sqlite_sequence SET seq = MAX(seq, (SELECT seq FROM sqlite_sequence WHERE name = 'push_deliveries'))
WHERE name = 'push_deliveries_v9' AND EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'push_deliveries');

DROP TRIGGER push_new_notification;
DROP TRIGGER push_new_message;
DROP TABLE push_deliveries;
ALTER TABLE push_deliveries_v9 RENAME TO push_deliveries;

CREATE INDEX push_deliveries_ready ON push_deliveries(ready_at, id);
CREATE INDEX push_deliveries_notification ON push_deliveries(notification_id);
CREATE INDEX push_deliveries_message ON push_deliveries(message_seq);
CREATE INDEX push_deliveries_moderation ON push_deliveries(moderation_event_id);
CREATE INDEX push_deliveries_chat_event ON push_deliveries(chat_event_seq);

CREATE TRIGGER push_new_notification AFTER INSERT ON notifications
WHEN new.is_read = 0 BEGIN
    INSERT OR IGNORE INTO push_deliveries(device_id, notification_id)
    SELECT id, new.id FROM push_devices
    WHERE did = new.recipient_did AND registered_at >= unixepoch() - 2592000;
END;

CREATE TRIGGER push_new_message AFTER INSERT ON chat_messages
WHEN new.body IS NOT NULL BEGIN
    INSERT OR IGNORE INTO push_deliveries(device_id, message_seq)
    SELECT d.id, new.seq FROM chat_members m JOIN push_devices d ON d.did = m.did
    WHERE m.convo_id = new.convo_id AND m.did <> new.sender_did
      AND m.status IN ('request', 'accepted') AND m.muted = 0
      AND d.age_restricted = 0 AND d.registered_at >= unixepoch() - 2592000;
END;

CREATE TRIGGER push_new_chat_event AFTER INSERT ON chat_push_events BEGIN
    INSERT INTO push_deliveries(device_id, chat_event_seq)
    SELECT id, new.event_seq FROM push_devices
    WHERE did = new.recipient_did AND age_restricted = 0 AND registered_at >= unixepoch() - 2592000;
END;

CREATE TRIGGER push_done_chat_event AFTER DELETE ON push_deliveries
WHEN old.chat_event_seq IS NOT NULL
 AND NOT EXISTS (SELECT 1 FROM push_deliveries WHERE chat_event_seq = old.chat_event_seq) BEGIN
    DELETE FROM chat_push_events WHERE event_seq = old.chat_event_seq;
END;

CREATE VIEW moderation_inbox_push_events AS
SELECT e.id, e.owner_did FROM moderation_inbox_events e
LEFT JOIN moderation_inbox_settings s ON s.did = e.owner_did
WHERE NOT COALESCE(julianday(CASE e.section
    WHEN 'reports' THEN s.reports_seen_at
    WHEN 'subjects' THEN s.subjects_seen_at
    ELSE s.account_seen_at END) >= julianday(e.created_at), 0)
AND COALESCE(CASE
    WHEN e.section = 'reports' THEN s.reports_enabled
    WHEN json_extract(e.target_json, '$.actionType') IN ('labelApplied', 'labelRemoved')
        AND e.reason IN ('actionTaken', 'actionReversed') THEN s.labels_enabled
    ELSE s.account_enabled END, 1)
-- One approval can produce an appeal outcome and a reversal for its history.
AND NOT (e.reason = 'actionReversed' AND COALESCE(s.account_enabled, 1) AND EXISTS (
    SELECT 1 FROM moderation_inbox_events a
    WHERE a.notice_id = e.notice_id AND a.reason = 'appealResolved' AND a.created_at = e.created_at
));

CREATE TRIGGER push_new_moderation_event AFTER INSERT ON moderation_inbox_events
WHEN EXISTS (SELECT 1 FROM moderation_inbox_push_events WHERE id = new.id) BEGIN
    INSERT INTO push_deliveries(device_id, moderation_event_id)
    SELECT id, new.id FROM push_devices
    WHERE did = new.owner_did AND registered_at >= unixepoch() - 2592000;
END;
