use crate::{views::visibility::actors_blocked, xrpc::chat::revision};
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeMap;

pub(in crate::xrpc) enum ChatEventKind {
    Reaction,
    Added,
    Removed { was_request: bool },
    JoinRequestRejected,
}

pub(in crate::xrpc) fn queue_chat_event(
    conn: &Connection,
    event: i64,
    actor: &str,
    recipient: &str,
    kind: ChatEventKind,
) -> rusqlite::Result<()> {
    let (reason, request_channel) = match kind {
        ChatEventKind::Reaction => ("chat-reaction", false),
        ChatEventKind::Added => ("chat-added-to-group", false),
        ChatEventKind::Removed { was_request } => ("chat-removed-from-group", was_request),
        ChatEventKind::JoinRequestRejected => ("chat-join-request-rejected", true),
    };
    conn.execute(
        "INSERT INTO chat_push_events(event_seq, recipient_did, actor_did, reason, request_channel)
         SELECT ?1, ?2, ?3, ?4, ?5 WHERE ?2 != ?3 AND EXISTS (
           SELECT 1 FROM push_devices WHERE did = ?2
              AND age_restricted = 0 AND registered_at >= unixepoch() - 2592000
         ) AND NOT EXISTS (
           SELECT 1 FROM chat_events e JOIN chat_members m ON m.convo_id = e.convo_id
           WHERE e.seq = ?1 AND m.did = ?2 AND m.muted = 1
         )",
        params![event, recipient, actor, reason, request_channel],
    )?;
    Ok(())
}

pub(super) fn payload(
    conn: &Connection,
    event: i64,
    recipient: &str,
) -> rusqlite::Result<Option<BTreeMap<&'static str, String>>> {
    let active_actor = crate::account_state::active_local_user_sql("actor");
    let eligible = conn.prepare_cached(&format!(
        "WITH entry AS (
            SELECT e.seq, e.convo_id, e.message_seq, e.detail, p.reason, p.actor_did,
                   m.status, m.visible_after, prefs.value AS prefs,
                   CASE WHEN m.status = 'request' OR (m.status IS NULL AND p.request_channel)
                        THEN '$.chatRequest' ELSE '$.chat' END AS channel
            FROM chat_push_events p JOIN chat_events e ON e.seq = p.event_seq
            JOIN users actor ON actor.did = p.actor_did AND {active_actor}
            LEFT JOIN chat_members m ON m.convo_id = e.convo_id AND m.did = p.recipient_did
                AND m.status IN ('request', 'accepted')
            LEFT JOIN chat_notification_preferences prefs ON prefs.did = p.recipient_did
            WHERE p.event_seq = ?1 AND p.recipient_did = ?2 AND COALESCE(m.muted, 0) = 0
         )
         SELECT reason, convo_id, message_seq, actor_did FROM entry
         WHERE COALESCE(json_extract(prefs, channel || '.push'), 1)
         AND (COALESCE(json_extract(prefs, channel || '.include'), 'all') = 'all'
             OR EXISTS(SELECT 1 FROM follows WHERE follower_did = ?2 AND followee_did = actor_did))
         AND CASE reason
           WHEN 'chat-reaction' THEN status IS NOT NULL AND message_seq > visible_after
                AND EXISTS (
                  SELECT 1 FROM chat_messages x JOIN chat_reactions r ON r.message_seq = x.seq
                  JOIN chat_members sender ON sender.convo_id = x.convo_id AND sender.did = r.sender_did
                  WHERE x.seq = entry.message_seq AND x.sender_did = ?2 AND x.body IS NOT NULL
                    AND sender.status IN ('request', 'accepted') AND x.seq > sender.visible_after
                    AND r.sender_did = actor_did AND r.value = json_extract(entry.detail, '$.reaction.value')
                    AND r.created_at = json_extract(entry.detail, '$.reaction.createdAt'))
                AND NOT EXISTS (SELECT 1 FROM chat_hidden_messages h
                  WHERE h.viewer_did = ?2 AND h.message_seq = entry.message_seq)
           WHEN 'chat-added-to-group' THEN status IS NOT NULL AND message_seq > visible_after
           WHEN 'chat-removed-from-group' THEN status IS NULL AND EXISTS (
                SELECT 1 FROM chat_kicked_members k WHERE k.convo_id = entry.convo_id AND k.did = ?2)
           WHEN 'chat-join-request-rejected' THEN status IS NULL AND NOT EXISTS (
                SELECT 1 FROM chat_join_requests j WHERE j.convo_id = entry.convo_id AND j.did = ?2)
           ELSE 0 END
         AND (reason IN ('chat-reaction', 'chat-added-to-group') OR NOT EXISTS (
           SELECT 1 FROM chat_event_receipts next JOIN chat_events e ON e.seq = next.event_seq
           WHERE next.viewer_did = ?2 AND e.convo_id = entry.convo_id AND e.seq > entry.seq
              AND e.kind IN ('logBeginConvo', 'logOutgoingJoinRequest')
         ))",
    ))?.query_row(params![event, recipient], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, Option<i64>>(2)?,
            row.get::<_, String>(3)?))
    }).optional()?;
    let Some((reason, convo, message, actor)) = eligible else {
        return Ok(None);
    };
    if actors_blocked(conn, Some(recipient), &actor)? {
        return Ok(None);
    }
    let reaction = reason == "chat-reaction";
    let mut data = BTreeMap::from([
        ("reason", reason),
        ("convoId", convo),
        ("recipientDid", recipient.to_owned()),
    ]);
    if reaction && let Some(message) = message {
        data.insert("messageId", revision(message));
    }
    Ok(Some(data))
}
