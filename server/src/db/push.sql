CREATE TABLE push_devices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    platform TEXT NOT NULL CHECK (platform IN ('ios', 'android')),
    app_id TEXT NOT NULL,
    token TEXT NOT NULL,
    age_restricted INTEGER NOT NULL DEFAULT 0,
    registered_at INTEGER NOT NULL,
    generation INTEGER NOT NULL DEFAULT 1,
    UNIQUE (did, platform, app_id, token)
);

CREATE TABLE push_deliveries (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    device_id INTEGER NOT NULL REFERENCES push_devices(id) ON DELETE CASCADE,
    notification_id INTEGER REFERENCES notifications(id) ON DELETE CASCADE,
    message_seq INTEGER REFERENCES chat_messages(seq) ON DELETE CASCADE,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()),
    ready_at INTEGER NOT NULL DEFAULT (unixepoch()),
    attempts INTEGER NOT NULL DEFAULT 0,
    lease TEXT,
    lease_generation INTEGER,
    CHECK ((notification_id IS NULL) <> (message_seq IS NULL)),
    UNIQUE (device_id, notification_id),
    UNIQUE (device_id, message_seq)
);

CREATE INDEX push_deliveries_ready ON push_deliveries(ready_at, id);
CREATE INDEX push_deliveries_notification ON push_deliveries(notification_id);
CREATE INDEX push_deliveries_message ON push_deliveries(message_seq);
CREATE INDEX push_devices_registered ON push_devices(registered_at);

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
