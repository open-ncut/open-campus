# 网页管理后台运维

网页管理后台由 `open-campus-server` 直接提供（路由前缀 `/admin/ui/`），使用 Askama 服务端模板与本地托管的 `htmx 2.0.4`（无外部 CDN，无前端构建）。

**访问边界**：后台**只允许服务器本机访问，不对外网暴露**。生产反向代理（`deploy/closed/nginx.conf`）对 `/admin` 与 `/admin/*` 统一返回 `404`；此外服务端对任何携带 `X-Forwarded-For`、`X-Real-IP` 或 `Forwarded` 头的 `/admin/ui/*` 请求（含登录页与静态资源）直接返回 `404` 兜底，防止日后误配反代导致暴露。

## 添加第一个管理员

管理员名单存放在 SQLite 的 `admins` 表中，网页端只读展示，**只能**通过受控脚本 `scripts/admin.sh`（底层调用 `open-campus-server admin ...`）增删。脚本会自动校验目标必须是本站活跃账号（`is_external = 0` 且 `account_type = 'active'`），并在同一事务内向 `moderation_audit_log` 写入 `admin-add` / `admin-remove` 审计记录。

- 容器存在时默认走 `podman exec open-campus-api open-campus-server admin ...`，可用 `OPEN_CAMPUS_CONTAINER` 指定容器名。
- 本地无容器时回退到 `cargo run --quiet --manifest-path Cargo.toml --bin open-campus-server -- admin ...`，需设置 `OPEN_CAMPUS_DB_PATH` 或在包含本地 `data/` 目录的路径下执行。

1. 添加管理员 DID：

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

## 通过 SSH 隧道访问后台

### 环境变量：`OPEN_CAMPUS_ADMIN_ORIGIN`

生产环境下 `OPEN_CAMPUS_PUBLIC_URL` 是公网域名（如 `https://campus.example.edu`），通过 SSH 隧道访问时浏览器发出的 `Origin` 会是本地端口（如 `http://localhost:8443`）。为避免放宽 CSRF 校验，在服务器 `server.env` 中显式配置：

```env
OPEN_CAMPUS_ADMIN_ORIGIN=http://localhost:8443
```

- `OPEN_CAMPUS_ADMIN_ORIGIN` **必须是回环地址**（`localhost`、`127.0.0.1` 或 `[::1]`，不含路径和查询串）；若配置成非回环地址，`open-campus-server` 在启动校验阶段会直接报错退出，且运行时也不会信任该来源。
- 生产环境签发的 `oc_admin` Cookie 带 `Secure` 属性。**Chromium 与 Firefox 均将 `http://localhost` 视为安全上下文（potentially trustworthy origin）**，通过 `http://localhost:8443` 隧道访问时会正常保存与发送带 `Secure` 的 Cookie；建议统一使用 `http://localhost:<port>` 访问（避免使用自定义域名或非回环 IP）。

### 方式一：systemd 封闭部署（`deploy/closed/`）

- 实际监听：`open-campus.service` 固定设置 `OPEN_CAMPUS_HOST=127.0.0.1`（默认端口 `3000`），且配合 `IPAddressDeny=any` / `IPAddressAllow=localhost`，**未对公网开放**；`nginx.conf` 对 `/admin` 与 `/admin/*` 返回 `404`。
- 操作步骤：

1. 在服务器的 `/etc/open-campus/server.env` 中加入并重启服务：

```env
OPEN_CAMPUS_ADMIN_ORIGIN=http://localhost:8443
```

```sh
sudo systemctl restart open-campus.service
```

2. 在管理员本机建立 SSH 本地端口转发（将本机 `8443` 转发到服务器回环 `127.0.0.1:3000`）：

```sh
ssh -N -L 8443:127.0.0.1:3000 <user>@<server>
```

3. 在本机浏览器打开 `http://localhost:8443/admin/ui/login`。

### 方式二：Podman 部署（`deploy/podman/`）

- 实际监听：`open-campus-api` 默认仅接入 `--internal` 内部网络 `open-campus-internal`（容器内监听 `0.0.0.0:3000`），**宿主机与公网均未暴露端口**；`open-campus-edge` 的 nginx 仅发布 `127.0.0.1:8080` 且对 `/admin` 与 `/admin/*` 返回 `404`。
- 操作步骤：

1. 在宿主机 `"$config_dir/server.env"` 中加入：

```env
OPEN_CAMPUS_ADMIN_ORIGIN=http://localhost:8443
```

2. 重建 `open-campus-api` 时**仅向宿主机回环**发布 `3000` 端口（切勿绑定 `0.0.0.0`，否则会暴露到公网）：

```sh
podman rm -f open-campus-api
podman run -d --name open-campus-api --restart unless-stopped --cap-drop=all \
  --userns keep-id:uid=10001,gid=10001 --network open-campus-internal \
  -p 127.0.0.1:3000:3000 \
  --env-file "$config_dir/server.env" -e OPEN_CAMPUS_HOST=0.0.0.0 -e OPEN_CAMPUS_PORT=3000 \
  --health-cmd 'curl -fsS http://127.0.0.1:3000/health' --health-interval 30s --health-timeout 3s \
  -v open-campus-data:/var/lib/open-campus \
  ghcr.io/open-ncut/open-campus-server:latest
```

3. 在管理员本机建立 SSH 隧道并打开后台：

```sh
ssh -N -L 8443:127.0.0.1:3000 <user>@<server>
```

然后在浏览器访问 `http://localhost:8443/admin/ui/login`。

### 本地开发

本地开发运行 `just server` 时，服务监听 `http://localhost:3000`，可直接访问 `http://localhost:3000/admin/ui/login`（无需额外配置 `OPEN_CAMPUS_ADMIN_ORIGIN`）。

## 登录与页面

1. 打开 `/admin/ui/login`，输入管理员账号（Handle / 邮箱 / DID）与**主密码**登录：
   - **不支持 App Password**（包括 `privileged` App Password），提交 App Password 会被拒绝。
   - 若账号开启了邮箱登录验证码（`email_auth_factor`），首次提交主密码后会发送验证码到绑定邮箱，按页面提示填入即可完成登录。
2. 登录成功后服务器签发 `oc_admin` cookie（`HttpOnly; SameSite=Strict; Path=/admin; Max-Age=7200`，生产环境额外带 `Secure`），并跳转至 `/admin/ui/`。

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
