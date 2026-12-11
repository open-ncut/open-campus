use open_campus_server::{admin, db::Db};
use rusqlite::params;
use std::process::Command;
use uuid::Uuid;

fn insert_user(db: &Db, did: &str, handle: &str, is_external: i64, account_type: &str) {
    db.with_conn(|conn| {
        conn.execute(
            "INSERT INTO users (did, handle, is_external, account_type, lifecycle_state, created_at)
             VALUES (?1, ?2, ?3, ?4, 'active', '2026-12-11T00:00:00Z')",
            params![did, handle, is_external, account_type],
        )
        .unwrap();
    });
}

#[test]
fn admin_add_list_remove_and_audit_transaction() {
    let db = Db::open_in_memory().unwrap();
    insert_user(&db, "did:plc:alice", "alice.campus.test", 0, "active");
    insert_user(&db, "did:plc:ext", "ext.campus.test", 1, "shadow");
    insert_user(
        &db,
        "did:plc:anon",
        "anon-1.campus.test",
        0,
        "anonymous_mirror",
    );

    // Rejects unknown, external, and non-local accounts.
    assert!(
        admin::add_admin(&db, "did:plc:missing", None, "script:ops")
            .unwrap_err()
            .contains("user not found")
    );
    assert!(
        admin::add_admin(&db, "did:plc:ext", Some("nope"), "script:ops")
            .unwrap_err()
            .contains("cannot add external or non-local user")
    );
    assert!(
        admin::add_admin(&db, "did:plc:anon", Some("nope"), "script:ops")
            .unwrap_err()
            .contains("cannot add external or non-local user")
    );
    assert!(admin::list_admins(&db).unwrap().is_empty());

    // Add local user succeeds and writes audit row atomically.
    let handle =
        admin::add_admin(&db, "did:plc:alice", Some("primary admin"), "script:ops").unwrap();
    assert_eq!(handle, "alice.campus.test");
    assert!(
        db.with_conn(|c| admin::is_admin(c, "did:plc:alice"))
            .unwrap()
    );

    let listed = admin::list_admins(&db).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].did, "did:plc:alice");
    assert_eq!(listed[0].handle, "alice.campus.test");
    assert_eq!(listed[0].note.as_deref(), Some("primary admin"));
    assert_eq!(listed[0].created_by.as_deref(), Some("script:ops"));

    // Updating an existing admin preserves note when None and updates created_by.
    admin::add_admin(&db, "did:plc:alice", None, "script:ops2").unwrap();
    let listed = admin::list_admins(&db).unwrap();
    assert_eq!(listed[0].note.as_deref(), Some("primary admin"));
    assert_eq!(listed[0].created_by.as_deref(), Some("script:ops2"));

    // Remove succeeds and removes from admins table.
    admin::remove_admin(&db, "did:plc:alice", "script:ops3").unwrap();
    assert!(
        !db.with_conn(|c| admin::is_admin(c, "did:plc:alice"))
            .unwrap()
    );
    assert!(admin::list_admins(&db).unwrap().is_empty());

    // Removing again fails and does not add an extra audit row.
    assert!(
        admin::remove_admin(&db, "did:plc:alice", "script:ops4")
            .unwrap_err()
            .contains("admin not found")
    );

    let audit_rows: Vec<(String, String, String, Option<String>)> = db.with_conn(|conn| {
        let mut stmt = conn
            .prepare(
                "SELECT actor, action, target, details_json
                 FROM moderation_audit_log
                 ORDER BY id ASC",
            )
            .unwrap();
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    });
    assert_eq!(audit_rows.len(), 3);
    assert_eq!(audit_rows[0].0, "script:ops");
    assert_eq!(audit_rows[0].1, "admin-add");
    assert_eq!(audit_rows[0].2, "did:plc:alice");
    assert!(
        audit_rows[0]
            .3
            .as_deref()
            .unwrap()
            .contains("primary admin")
    );

    assert_eq!(audit_rows[1].0, "script:ops2");
    assert_eq!(audit_rows[1].1, "admin-add");
    assert_eq!(audit_rows[1].2, "did:plc:alice");

    assert_eq!(audit_rows[2].0, "script:ops3");
    assert_eq!(audit_rows[2].1, "admin-remove");
    assert_eq!(audit_rows[2].2, "did:plc:alice");
}

#[test]
fn admin_cli_subcommands_work_end_to_end() {
    let db_path = std::env::temp_dir().join(format!("open-campus-admin-cli-{}.db", Uuid::new_v4()));
    let db = Db::open(&db_path).unwrap();
    insert_user(&db, "did:plc:local", "local.campus.test", 0, "active");
    insert_user(&db, "did:plc:shadow", "shadow.campus.test", 1, "shadow");
    drop(db);

    let bin = env!("CARGO_BIN_EXE_open-campus-server");
    let run = |args: &[&str]| {
        Command::new(bin)
            .args(args)
            .env("OPEN_CAMPUS_DB_PATH", &db_path)
            .output()
            .unwrap()
    };

    // External user rejected by CLI.
    let bad = run(&["admin", "add", "did:plc:shadow"]);
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("cannot add external or non-local user"));

    // Local user added by CLI.
    let added = run(&[
        "admin",
        "add",
        "did:plc:local",
        "--note",
        "campus ops",
        "--actor",
        "script:test",
    ]);
    assert!(
        added.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&added.stderr)
    );
    assert!(
        String::from_utf8_lossy(&added.stdout)
            .contains("Added admin: did:plc:local (local.campus.test)")
    );

    // List prints TSV header + row.
    let listed = run(&["admin", "list"]);
    assert!(listed.status.success());
    let stdout = String::from_utf8_lossy(&listed.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "did\thandle\tnote\tcreated_at\tcreated_by");
    assert!(lines[1].starts_with("did:plc:local\tlocal.campus.test\tcampus ops\t"));
    assert!(lines[1].ends_with("\tscript:test"));

    // Remove succeeds.
    let removed = run(&["admin", "remove", "did:plc:local", "--actor=script:test"]);
    assert!(removed.status.success());
    assert!(String::from_utf8_lossy(&removed.stdout).contains("Removed admin: did:plc:local"));

    // List now only has header.
    let empty = run(&["admin", "list"]);
    assert!(empty.status.success());
    assert_eq!(
        String::from_utf8_lossy(&empty.stdout),
        "did\thandle\tnote\tcreated_at\tcreated_by\n"
    );

    let _ = std::fs::remove_file(&db_path);
    let _ = std::fs::remove_file(db_path.with_extension("db-wal"));
    let _ = std::fs::remove_file(db_path.with_extension("db-shm"));
}
