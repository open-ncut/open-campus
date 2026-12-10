# 可信认证者运维

`trusted_verifiers` 名单控制哪些本站账号拥有可信认证者身份与认证签发权限。增删名单统一走受控脚本 `scripts/trusted-verifier.sh`（自动校验目标为本站账号 `is_external = 0`，并在同一事务里写 `verification_audit_log`）：

- 容器存在时默认走 `podman exec open-campus-api open-campus-server trusted-verifier ...`，可用 `OPEN_CAMPUS_CONTAINER` 指定容器名。
- 本地无容器时回退到 `cargo run --quiet --manifest-path server/Cargo.toml -- trusted-verifier ...`，需设置 `OPEN_CAMPUS_DB_PATH` 或在包含本地 `data/` 目录的路径下执行。

## 名单管理

加入可信认证者 DID（以线上官方号 `official.open.oak.md` 为例）：

```sh
./scripts/trusted-verifier.sh add did:plc:vcwy72su266i5wui6gcaq5ru \
  --note "Open Campus 官方账号" \
  --actor "script:$(whoami)@$(hostname -s)"
```

停止某账号继续签发（不影响已签发认证）时移除：

```sh
./scripts/trusted-verifier.sh remove did:plc:vcwy72su266i5wui6gcaq5ru \
  --actor "script:$(whoami)@$(hostname -s)"
```

查看当前名单（输出 `did`、`handle`、`note`、`created_at`、`created_by`）：

```sh
./scripts/trusted-verifier.sh list
```

## 审计查询 SQL

生产 Podman 部署下，数据库位于 `open-campus-data` 卷内的 `open-campus.db`（例如 `DB_PATH="$(podman volume inspect -f '{{.Mountpoint}}' open-campus-data)/open-campus.db"`）。查询签发/撤销与名单变更记录（关联 `app_passwords` 取操作者名称）：

```sh
sqlite3 -header -column "$DB_PATH" <<'SQL'
SELECT
  l.id,
  l.created_at,
  l.action,
  l.issuer_did,
  l.subject_did,
  COALESCE(ap.name, json_extract(l.details_json, '$.actor'), '<main-password>') AS operator,
  ap.name AS app_password_name,
  l.app_password_id,
  l.uri,
  l.details_json
FROM verification_audit_log l
LEFT JOIN app_passwords ap ON ap.id = l.app_password_id
ORDER BY l.id DESC
LIMIT 50;
SQL
```

## 事故清场步骤

从 `trusted_verifiers` 移除账号只停止新签发，不会撤销其已签发的认证。如果认证者账号被盗或发生批量误签发，先停用该账号的全部 App Password、重置密码并撤销现有会话，再按以下步骤清场：

1. 用 `VACUUM INTO` 备份数据库（权限 `600`）：

```sh
DB_PATH="$(podman volume inspect -f '{{.Mountpoint}}' open-campus-data)/open-campus.db"
BACKUP_PATH="/root/open-campus-db-$(date +%Y%m%d-%H%M%S).db"
(umask 077 && sqlite3 "$DB_PATH" "VACUUM INTO '$BACKUP_PATH';")
ls -la "$BACKUP_PATH"
```

2. 将模板中的 `did:plc:REPLACE_WITH_ISSUER_DID`（官号为 `did:plc:vcwy72su266i5wui6gcaq5ru`）、`REPLACE_WITH_OPERATOR` 和 `REPLACE_WITH_REASON` 替换为实际值，在单个事务内写 `revoke-all` 审计、删除该 issuer 的 `verified`/`unverified` 通知、`verifications`、`aux_records`（仅 `app.bsky.graph.verification`），并删除 `trusted_verifiers` 行（不影响 `did:web:open.oak.md` 对官方号的既有认证）：

```sh
sqlite3 "$DB_PATH" <<'SQL'
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;

BEGIN IMMEDIATE;

INSERT INTO verification_audit_log (
  action,
  issuer_did,
  subject_did,
  uri,
  app_password_id,
  details_json,
  created_at
)
VALUES (
  'revoke-all',
  'did:plc:REPLACE_WITH_ISSUER_DID',
  NULL,
  NULL,
  NULL,
  json_object(
    'actor', 'REPLACE_WITH_OPERATOR',
    'reason', 'REPLACE_WITH_REASON',
    'revoked_verifications', (
      SELECT COUNT(*) FROM verifications
      WHERE issuer_did = 'did:plc:REPLACE_WITH_ISSUER_DID'
    )
  ),
  strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
);

DELETE FROM notifications
WHERE author_did = 'did:plc:REPLACE_WITH_ISSUER_DID'
  AND reason IN ('verified', 'unverified');

DELETE FROM verifications
WHERE issuer_did = 'did:plc:REPLACE_WITH_ISSUER_DID';

DELETE FROM aux_records
WHERE author_did = 'did:plc:REPLACE_WITH_ISSUER_DID'
  AND collection = 'app.bsky.graph.verification';

DELETE FROM trusted_verifiers
WHERE did = 'did:plc:REPLACE_WITH_ISSUER_DID';

COMMIT;
SQL
```

3. 复核清场结果（四项剩余计数应均为 `0`，审计表可见 `revoke-all` 记录）：

```sh
sqlite3 -header -column "$DB_PATH" <<'SQL'
SELECT
  (SELECT COUNT(*) FROM trusted_verifiers WHERE did = 'did:plc:REPLACE_WITH_ISSUER_DID') AS trusted_left,
  (SELECT COUNT(*) FROM verifications WHERE issuer_did = 'did:plc:REPLACE_WITH_ISSUER_DID') AS verifications_left,
  (SELECT COUNT(*) FROM aux_records WHERE author_did = 'did:plc:REPLACE_WITH_ISSUER_DID' AND collection = 'app.bsky.graph.verification') AS aux_left,
  (SELECT COUNT(*) FROM notifications WHERE author_did = 'did:plc:REPLACE_WITH_ISSUER_DID' AND reason IN ('verified', 'unverified')) AS notifications_left;

SELECT id, action, issuer_did, details_json, created_at
FROM verification_audit_log
WHERE action = 'revoke-all'
ORDER BY id DESC
LIMIT 5;
SQL
```
