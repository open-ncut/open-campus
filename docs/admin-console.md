# 网页管理后台运维

网页管理后台由 `open-campus-server` 直接提供（路由前缀 `/admin/ui/`），使用 Askama 服务端模板与本地托管的 `htmx 2.0.4`（无外部 CDN，无前端构建）。

## 添加第一个管理员

管理员名单存放在 SQLite 的 `admins` 表中，网页端只读展示，**只能**通过受控脚本 `scripts/admin.sh`（底层调用 `open-campus-server admin ...`）增删。脚本会自动校验目标必须是本站活跃账号（`is_external = 0` 且 `account_type = 'active'`），并在同一事务内向 `moderation_audit_log` 写入 `admin-add` / `admin-remove` 审计记录。

- 容器存在时默认走 `podman exec open-campus-api open-campus-server admin ...`，可用 `OPEN_CAMPUS_CONTAINER` 指定容器名。
- 本地无容器时回退到 `cargo run --quiet --manifest-path server/Cargo.toml -- admin ...`，需设置 `OPEN_CAMPUS_DB_PATH` 或在包含本地 `data/` 目录的路径下执行。

1. 先查询目标用户的 DID（例如通过数据库或站内身份解析接口）：

```sh
./scripts/admin.sh add did:plc:REPLACE_WITH_ADMIN_DID \
  --note "主管理员" \
  --actor "script:$(whoami)@$(hostname -s)"
```

2. 查看当前管理员名单（输出 `did`、`handle`、`note`、`created_at`、`created_by`）：

```sh
./scripts/admin.sh list
```

3. 移除管理员（移除后该账号持有的 `oc_admin` 会话 cookie 会在下一次请求时**立即失效**，无需等待过期）：

```sh
./scripts/admin.sh remove did:plc:REPLACE_WITH_ADMIN_DID \
  --actor "script:$(whoami)@$(hostname -s)"
```

## 登录与使用

1. 打开管理后台登录页：
   - 本地开发：`http://localhost:3000/admin/ui/login`
   - 生产部署：通过部署侧允许的回环隧道（如 SSH 端口转发）或经运维确认的反向代理访问 `/admin/ui/login`（注意请求的 `Origin` 需与 `OPEN_CAMPUS_PUBLIC_URL` 同源，否则写操作会被 CSRF 校验拒绝）。
2. 输入管理员账号（Handle / 邮箱 / DID）与**主密码**登录：
   - **不支持 App Password**（包括 `privileged` App Password），提交 App Password 会被拒绝。
   - 若账号开启了邮箱登录验证码（`email_auth_factor`），首次提交主密码后会发送验证码到绑定邮箱，按页面提示填入即可完成登录。
3. 登录成功后服务器签发 `oc_admin` cookie（`HttpOnly; SameSite=Strict; Path=/admin; Max-Age=7200`，生产环境额外带 `Secure`），并跳转至 `/admin/ui/`。

### 后台页面一览

| 路径 | 功能 |
| --- | --- |
| `/admin/ui/` | 概览：同步状态（支持 htmx 局部刷新） |
| `/admin/ui/reports` | 举报队列与详情处理（加/减标签、下架帖子、驳回举报） |
| `/admin/ui/appeals` | 申诉队列（通过 / 驳回申诉） |
| `/admin/ui/audit` | 审计日志（网页操作记操作者 DID，`admin_token` 调用记 `token`） |
| `/admin/ui/share` | 分享统计漏斗、按日明细与近期分享卡 |
| `/admin/ui/notices` | 发送系统通知（全站或指定 DID） |
| `/admin/ui/invites` | 管理员不限量签发与撤销邀请码 |
| `/admin/ui/admins` | 管理员名单（只读） |

## 静态资源校验

后台使用的 htmx 随二进制内嵌提供（`/admin/ui/static/htmx-2.0.4.min.js`），不访问任何外部 CDN：

- 文件：`server/src/admin/assets/htmx.min.js`
- 版本：`2.0.4`
- SHA256：`e209dda5c8235479f3166defc7750e1dbcd5a5c1808b7792fc2e6733768fb447`

## 事故处理

如怀疑某管理员账号主密码泄露：

1. 立即执行 `./scripts/admin.sh remove <did> --actor "script:incident"`，现有 `oc_admin` cookie 会立刻失效。
2. 触发该账号密码重置（会递增 `account_session_versions`，同时使所有旧会话与 `oc_admin` cookie 失效）。
3. 在 `/admin/ui/audit` 或数据库中检索 `moderation_audit_log WHERE actor = '<did>'` 与 `invite_audit_log WHERE actor_id = '<did>'` 排查异常操作。
