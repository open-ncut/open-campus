# 官方账号创建与 handle 验证 Runbook

适用范围：在 `https://open.oak.md` 创建 `Open Campus 官方` 账号，完成 handle 验证、资料设置和交接。

全程不要把密码、accessJwt、refreshJwt、恢复码写进命令历史、截图、仓库或群聊。

## 0. 先确认约束

生产环境使用：

```text
OPEN_CAMPUS_PUBLIC_URL=https://open.oak.md
OPEN_CAMPUS_DOMAIN=open.oak.md
OPEN_CAMPUS_SERVICE_DID=did:web:open.oak.md
```

账号 handle 由 `server/src/auth.rs` 的 `validate_handle` 校验：

- 必须以后缀 `.open.oak.md` 结尾。
- 后缀前只能有一个非空 label，不能带点。
- 不能使用保留前缀：`system`、`admin`、`root`、`labeler`、`verify`、`plc`、`dlxy`、`xym`、`treehole`，以及 `dlxy-*`、`xym-*`、`anon-*`。
- `open.oak.md` 是服务域名本身，**不是合法账号 handle**，`createAccount` 会返回 `Handle must end with the server domain`。
- `official.open.oak.md` 合法，作为正式号使用。
- `dev.open.oak.md` 也合法，但语义像测试环境，不用于正式号。

> handle 解析走本地 `users` 表和 PLC DID 文档，不需要给账号单独加 DNS TXT 或 `.well-known/atproto-did`。`open.oak.md` 的 `.well-known` 是服务 DID 用的，不是账号 handle 用的。

## 1. 上线前检查

### 1.1 服务可用

```sh
curl -sS https://open.oak.md/xrpc/com.atproto.server.describeServer
```

确认返回里包含：

```json
{
  "did": "did:web:open.oak.md",
  "availableUserDomains": [".open.oak.md"],
  "inviteCodeRequired": false
}
```

### 1.2 handle 可用

```sh
curl -sS 'https://open.oak.md/xrpc/com.atproto.temp.checkHandleAvailability?handle=official.open.oak.md'
```

可用时返回：

```json
{
  "handle": "official.open.oak.md",
  "result": {
    "$type": "com.atproto.temp.checkHandleAvailability#resultAvailable"
  }
}
```

如果返回 `#resultUnavailable`，按返回的 `suggestions` 换一个单级子域，例如 `hello.open.oak.md`、`news.open.oak.md`，不要硬试保留前缀。

## 2. 创建账号

需要准备：

- 项目专用邮箱（不要用个人邮箱）。
- 至少 8 位的强密码，存进密码管理器。
- `oak443` 在场，负责后续 PDS/认证排障。

执行：

```sh
umask 077
read -rsp 'Official account password (>= 8 chars): ' OC_PASSWORD; echo
export OC_PASSWORD

python3 - <<'PY' > /tmp/oc-account-request.json
import json, os
print(json.dumps({
    "handle": "official.open.oak.md",
    "email": "<project-email>",
    "password": os.environ["OC_PASSWORD"],
}))
PY

curl -sS -X POST 'https://open.oak.md/xrpc/com.atproto.server.createAccount' \
  -H 'Content-Type: application/json' \
  --data @/tmp/oc-account-request.json \
  > /tmp/oc-account.json

rm -f /tmp/oc-account-request.json
unset OC_PASSWORD
```

检查结果：

```sh
python3 -c 'import json; d=json.load(open("/tmp/oc-account.json")); print(d.get("did") or d); print(d.get("handle") or "")'
```

预期：

```text
did:plc:...
official.open.oak.md
```

`/tmp/oc-account.json` 里包含 `accessJwt` 和 `refreshJwt`，只用于本次配置；先保留到第 4 节完成后再删除。

如果 `createAccount` 报错：

| 错误 | 处理 |
| :--- | :--- |
| `Handle must end with the server domain` | handle 写成了 `open.oak.md`，改成 `official.open.oak.md` |
| `Handle is reserved or already used` | 换一个单级子域，先跑 `checkHandleAvailability` |
| `Handle or email already exists` | 换项目邮箱，或确认该邮箱是否已注册 |
| 密码错误 | 密码至少 8 位；不要重试到限流 |

## 3. 验证 handle

```sh
curl -sS 'https://open.oak.md/xrpc/com.atproto.identity.resolveHandle?handle=official.open.oak.md'
```

预期：

```json
{"did":"did:plc:..."}
```

再查完整身份：

```sh
curl -sS 'https://open.oak.md/xrpc/com.atproto.identity.resolveIdentity?identifier=official.open.oak.md'
```

预期包含：

- `did`：账号的 `did:plc:...`
- `handle`：`official.open.oak.md`
- `didDoc.alsoKnownAs`：包含 `at://official.open.oak.md`
- `didDoc.service[0].serviceEndpoint`：`https://open.oak.md`

也可以直接查 PLC 文档：

```sh
curl -sS "https://open.oak.md/plc/<did>"
```

## 4. 设置资料

优先用客户端操作，避免手动处理 blob：

1. 打开 `https://open.oak.md`，用 `official.open.oak.md` 和密码登录。
2. 设置显示名：`Open Campus 官方`。
3. 设置简介、头像、横幅。不要使用校徽、校名。
4. 发布置顶 thread，内容见[模板](official-account-templates.md)。
5. 发布 3 条种子内容。
6. 把介绍 thread 设为置顶。
7. 在 Web 和 Android 各检查一次主页、认证标识、图片和链接。

如果要用 API 设置文字资料，先取 token：

```sh
ACCESS=$(python3 -c 'import json; print(json.load(open("/tmp/oc-account.json"))["accessJwt"])')
DID=$(python3 -c 'import json; print(json.load(open("/tmp/oc-account.json"))["did"])')
```

写入 profile：

```sh
curl -sS -X POST 'https://open.oak.md/xrpc/com.atproto.repo.putRecord' \
  -H "Authorization: Bearer $ACCESS" \
  -H 'Content-Type: application/json' \
  --data @- <<JSON
{
  "repo": "$DID",
  "collection": "app.bsky.actor.profile",
  "rkey": "self",
  "record": {
    "$type": "app.bsky.actor.profile",
    "displayName": "Open Campus 官方",
    "description": "Open Campus 平台官方。发布产品更新、故障通知和校园使用指南。\n服务时间：每天 9:00–23:00。\n反馈：直接回复官号。\n由 Open Campus 项目团队运营，不代表学校。",
    "createdAt": "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  }
}
JSON
```

头像、横幅和置顶建议走客户端；手动更新 profile record 时不要把已有字段覆盖掉。`putRecord` 会整体替换 profile record，先拉现有 record 再改，别把 `avatar`、`banner`、`pinnedPost` 冲掉。

配置完成后删除临时凭证：

```sh
shred -u /tmp/oc-account.json
unset ACCESS DID
```

## 5. 官方认证

当前仓库里 `verifications` 表只有读路径：`server/src/views.rs` 的 `build_verification_state` 会把它展示到 profile。没有公开的写入 XRPC。

上线前由 `oak443` 确认内部签发方式：

1. 如果有内部后台或脚本：用它签发，issuer 使用项目控制的 DID。
2. 如果没有：在维护窗口先备份数据库，再用受控 SQL 写入。`issuer_did` 必须已经存在于 `users` 表，否则外键会失败。
3. 如果 12/5 前搞不定：先不上认证标识，12/7 前给结论；不要在客户端伪造 badge。

### 本次执行记录（2026-12-03）

- subject：`official.open.oak.md` / `did:plc:vcwy72su266i5wui6gcaq5ru`
- issuer：`did:web:open.oak.md` / `system.open.oak.md`
- verification URI：`at://did:web:open.oak.md/app.bsky.graph.verification/official-open-campus-20261203`
- 方式：先 `VACUUM INTO` 备份生产库（`/root/open-campus-db-20261203-224831.db`，权限 `600`），再在事务里写入 `users` 服务行和 `verifications` 行。
- 结果：`app.bsky.actor.getProfile?actor=official.open.oak.md` 返回 `verification.verifiedStatus = "valid"`。

如果要在新环境复现，先确认 `did:web:<domain>` 和 `system.<domain>` 没有占用，再执行同样的两步写入；不要直接把生产库备份带进仓库。

表结构：

```text
verifications(
  uri,
  issuer_did,
  subject_did,
  handle_snapshot,
  display_name_snapshot,
  created_at
)
```

认证完成后，用普通用户账号看官方号主页，确认客户端显示官方标识；看不到就问 `oak443` 是不是客户端缓存或 profile 视图没刷新。

### 可信认证者管理

`trusted_verifiers` 名单控制哪些本站账号拥有可信认证者身份与认证签发权限。增删名单统一走受控脚本 `scripts/trusted-verifier.sh`（自动校验目标为本站账号 `is_external = 0`，并在同一事务里写 `verification_audit_log`）：

- 容器存在时默认走 `podman exec open-campus-api open-campus-server trusted-verifier ...`，可用 `OPEN_CAMPUS_CONTAINER` 指定容器名。
- 本地无容器时回退到 `cargo run --quiet --manifest-path server/Cargo.toml -- trusted-verifier ...`，需设置 `OPEN_CAMPUS_DB_PATH` 或在包含本地 `data/` 目录的路径下执行。

#### 加入官方 DID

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

#### 查看可信名单

```sh
./scripts/trusted-verifier.sh list
```

输出 `did`、`handle`、`note`、`created_at`、`created_by`。

#### 审计查询 SQL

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

#### 事故清场步骤

从 `trusted_verifiers` 移除账号只停止新签发，不会撤销其已签发的认证。如果认证者账号被盗或发生批量误签发，先按第 7 节“账号被盗”停用 App Password、重置密码并踢出 session，再按以下步骤清场：

1. 先用 `VACUUM INTO` 备份数据库（权限 `600`）：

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

## 6. 安全与交接

- [ ] PDS 账号开启 2FA。
- [ ] 为发布工具创建最小权限 App Password，不用主密码。
- [ ] 恢复码离线保存，honala 和 oak443 各一份。
- [ ] 密码、App Password、恢复码进密码管理器。
- [ ] 记录 DID、handle、PDS host、项目邮箱、创建时间、认证状态到内部交接文档；不要记录密码。
- [ ] 删除 `/tmp/oc-account.json` 和 `/tmp/oc-account-request.json`。
- [ ] 建号后 24 小时内检查一次登录设备和 App Password。

## 7. 出问题怎么回滚

### handle 写错

在正式公告前，重新登录获取 `accessJwt`，用主账号 session 改 handle：

```sh
curl -sS -X POST 'https://open.oak.md/xrpc/com.atproto.identity.updateHandle' \
  -H "Authorization: Bearer $ACCESS" \
  -H 'Content-Type: application/json' \
  --data '{"handle":"official.open.oak.md"}'
```

改完重新跑第 3 节的 `resolveHandle` 和 `resolveIdentity`。

### 账号被盗

1. 停用所有 App Password。
2. 重置密码，踢掉现有 session。
3. 检查是否被改 handle、简介、置顶。
4. 发一条“账号异常”说明，保留证据。
5. 通知 honala / oak443。

### 认证不可见

1. 确认 `verifications` 记录存在，`subject_did` 是官方号 DID。
2. 确认 `issuer_did` 在 `users` 表存在。
3. 用普通用户账号重新拉一次 profile，排除缓存。
4. 仍不可见就暂停正式公告，不要用其他方式“补一个 badge”。

## 8. 完成标准

- [ ] `describeServer` 返回 `.open.oak.md`
- [ ] `checkHandleAvailability` 返回 available
- [ ] `createAccount` 返回 `did:plc:...` 和 `official.open.oak.md`
- [ ] `resolveHandle` 返回正确 DID
- [ ] `resolveIdentity` 的 `didDoc.alsoKnownAs` 包含 `at://official.open.oak.md`
- [ ] 客户端显示 `@official.open.oak.md`
- [ ] 资料、置顶、3 条种子内容已发布
- [ ] 认证状态已确认（有或明确没有）
- [ ] 2FA、App Password、恢复码已交接
- [ ] 临时文件已删除
