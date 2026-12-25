# 账号治理与后台运维

生产环境强制开启全站登录墙（`OPEN_CAMPUS_REQUIRE_LOGIN=on`）与邀请制（`OPEN_CAMPUS_INVITE_REQUIRED=on`）。所有特权名单与邀请码均通过 CLI 或仅限本机/SSH 隧道访问的内嵌管理后台操作。

> 下方命令在 `open-campus/` 单仓使用 `just invite|admin|verifier`（自动识别 `open-campus-api` 容器或本地 `server/data/open-campus.db`）；在工作区远程操作线上服务器使用 `just ops-invite|ops-admin`（加 `--staging` 操作预发）。

## 1. 邀请码管理

普通用户每自然月（UTC+8）可在站内生成 2 个邀请码；管理员通过命令行或后台不限量签发（30 天有效、单次使用）：

```bash
just invite issue --count 5 --note "2026-batch"   # 签发邀请码
just invite list --status active                  # 查看有效邀请码
just invite revoke --prefix OC-XXXX --reason "误发" # 按前缀/ID/DID 撤销
```

## 2. 网页管理后台 (`/admin/ui/`)

后台由 `open-campus-server` 内嵌提供（Askama + 本地 `htmx 2.0.4`，无外部 CDN）。公网网关对 `/admin*` 一律返回 `404`，且服务端拒绝任何带反向代理转发头（`X-Forwarded-For` / `X-Real-IP` / `Forwarded`）的请求。

### 增删管理员名单

网页端只读展示管理员名单，增删只能走命令行（目标须为本站活跃账号，移除后现有 `oc_admin` 会话立即失效）：

```bash
just admin add did:plc:<管理员DID> --note "owner"
just admin list
just admin remove did:plc:<管理员DID>
```

### 访问后台

- **本地开发**：直接打开 `http://localhost:3000/admin/ui/login`。
- **线上 Podman 服务器（推荐）**：
  1. 确保服务器 `/etc/open-campus/server.env` 含 `OPEN_CAMPUS_ADMIN_ORIGIN=http://localhost:8443`（`just bootstrap` 已默认写入）。
  2. 在工作区根目录一键建立到内部容器的 SSH 隧道：
     ```bash
     just admin-tunnel            # 生产后台（加 --staging 连预发）
     ```
     （无 `server-ops/` 时手动转发：`API_IP=$(ssh root@<server> "podman inspect -f '{{range .NetworkSettings.Networks}}{{.IPAddress}} {{end}}' open-campus-api | awk '{print \$1}'") && ssh -N -L 127.0.0.1:8443:${API_IP}:3000 root@<server>`）
  3. 浏览器打开 `http://localhost:8443/admin/ui/login`，使用管理员账号与**主密码**登录（拒绝 App Password）。
- **原生 systemd 部署**：服务端监听 `127.0.0.1:3000`，执行 `ssh -N -L 127.0.0.1:8443:127.0.0.1:3000 root@<server>` 后访问同一地址。

### 值班操作

- **概览**显示待处理举报和申诉总数，点击可进入对应队列。「刷新状态」同时更新待办和同步状态。同步超时、失败与 `/health` 使用相同口径，只统计启用的源，两类可能重叠。
- **举报与申诉**处置后可在审计日志核对操作人和目标。通过申诉可能撤销标签或恢复帖子。分享统计按 UTC 自然日汇总。
- **系统通知**默认定向发送，填写本站活跃用户 DID，每行一个或用英文逗号分隔。全站发送需留空接收人并明确勾选确认。若请求中断，请先检查审计日志，避免重复发送。
- **邀请码**可按归属 DID 和状态筛选最近 100 条匹配记录。筛选条件与签发时的归属 DID 相互独立。新码仅在签发结果中显示一次，切换筛选或离开页面前请妥善保存。

## 3. 可信认证者 (`trusted_verifiers`)

控制哪些本站账号拥有官方认证签发权限：

```bash
just verifier add did:plc:<官方号DID> --note "官方账号"
just verifier list
just verifier remove did:plc:<官方号DID>   # 仅停止新签发，不影响已签发认证
```

### 认证者账号被盗应急清场

若认证者账号失守并发生恶意批量签发，先重置该账号密码、停用其 App Password，再备份 SQLite 并执行单事务清场（将 `<ISSUER_DID>`、`<OPERATOR>`、`<REASON>` 替换为实际值）：

```bash
DB_PATH="$(podman volume inspect -f '{{.Mountpoint}}' open-campus-data)/open-campus.db"
(umask 077 && sqlite3 "$DB_PATH" "VACUUM INTO '/root/open-campus-backup-$(date +%Y%m%d-%H%M%S).db';")

sqlite3 "$DB_PATH" <<'SQL'
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
BEGIN IMMEDIATE;
INSERT INTO verification_audit_log (action, issuer_did, details_json, created_at)
VALUES (
  'revoke-all', '<ISSUER_DID>',
  json_object('actor', '<OPERATOR>', 'reason', '<REASON>',
    'revoked_verifications', (SELECT COUNT(*) FROM verifications WHERE issuer_did = '<ISSUER_DID>')),
  strftime('%Y-%m-%dT%H:%M:%SZ', 'now')
);
DELETE FROM notifications WHERE author_did = '<ISSUER_DID>' AND reason IN ('verified', 'unverified');
DELETE FROM verifications WHERE issuer_did = '<ISSUER_DID>';
DELETE FROM aux_records WHERE author_did = '<ISSUER_DID>' AND collection = 'app.bsky.graph.verification';
DELETE FROM trusted_verifiers WHERE did = '<ISSUER_DID>';
COMMIT;
SQL
```
