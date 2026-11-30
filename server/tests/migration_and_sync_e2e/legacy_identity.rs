use open_campus_server::{config::Config, db::Db, views};

#[tokio::test]
async fn legacy_did_web_shadow_migration_regression() {
    let cfg = Config::from_env();
    let db = Db::open_in_memory().unwrap();
    let old_did = "did:web:campus.local:dlxy:u77";
    let old_handle = "dlxy-u77.campus.local";
    let old_uri = format!("at://{old_did}/app.bsky.feed.post/dlxy7701");

    db.with_conn(|conn| {
            conn.execute(
                "INSERT INTO users (did, handle, display_name, is_external, account_type, lifecycle_state, created_at)
                 VALUES (?1, ?2, '老版本影子', 1, 'shadow', 'shadow', '2026-01-01T00:00:00Z')",
                rusqlite::params![old_did, old_handle],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO posts (uri, rkey, cid, author_did, text, source, external_id, created_at)
                 VALUES (?1, 'dlxy7701', 'bafkreilegacy77', ?2, '旧库迁移测试', 'dlxy', 'dlxy:post:7701', '2026-01-01T00:00:00Z')",
                rusqlite::params![old_uri, old_did],
            )
            .unwrap();
        });

    db.migrate_legacy_identities(&cfg);

    let (new_did, new_handle, resolved_uri): (String, String, String) = db.with_conn(|conn| {
            let (d, h): (String, String) = conn
                .query_row(
                    "SELECT u.did, u.handle FROM external_identities e JOIN users u ON u.did = e.shadow_did
                     WHERE e.platform = 'dlxy' AND e.external_uid = '77'",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .unwrap();
            let ru = views::resolve_at_uri(conn, &old_uri);
            (d, h, ru)
        });

    assert!(new_did.starts_with("did:plc:"));
    assert_eq!(new_handle, "u77.dlxy.campus.local");
    assert_eq!(
        resolved_uri,
        format!("at://{new_did}/app.bsky.feed.post/dlxy7701")
    );
}
