# 封闭部署

本目录提供出网隔离配置。API 只监听回环，edge 对外，`campus-sync` 独立访问校园来源。启用原生推送时，由独立的推送单元联系 APNs 或 FCM。

## 拓扑

```text
用户 ──TLS──> open-campus-edge (nginx)
                 ├── /                         /srv/open-campus/web
                 └── /xrpc,/blobs,/plc,/health -> 127.0.0.1:3000
                                                        │
                                                open-campus.service
                                                IPAddressDeny=any
                                                IPAddressAllow=localhost
                                                        │
                                        /var/lib/open-campus/{db,blobs}
                                                        │
                                                campus-sync.service
                                                （负责采集出网）
```

API 用 systemd 地址过滤阻断非回环流量；edge 必须接受公网入站，因此 systemd 不能做双向过滤，需要时用 nftables 单独阻断出站。TLS 在本机 nginx 或前置负载均衡终止。

## 安装

1. 创建服务账号和共享组：

   ```bash
   groupadd --system open-campus
   groupadd --system open-campus-edge
   useradd --system --gid open-campus --home /var/lib/open-campus --shell /usr/sbin/nologin open-campus
   useradd --system --gid open-campus --home /var/lib/open-campus --shell /usr/sbin/nologin campus-sync
   useradd --system --gid open-campus-edge --home /var/lib/open-campus-edge --shell /usr/sbin/nologin open-campus-edge
   ```

2. 按公开地址构建 Web 与 Release 二进制，并安装产物：

   ```bash
   export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE=https://campus.example.edu
   export EXPO_PUBLIC_OPEN_CAMPUS_DID=did:web:campus.example.edu
   export EXPO_PUBLIC_PLC_DIRECTORY_URL=https://campus.example.edu/plc
   export OPEN_CAMPUS_PUBLIC_URL=https://campus.example.edu

   just setup
   just release

   install -m 0755 server/target/release/open-campus-server /usr/local/bin/open-campus-server
   install -m 0755 ../campus-sync/target/release/campus-sync /usr/local/bin/campus-sync
   install -d -m 0755 /srv/open-campus/web
   cp -a social-app/dist/. /srv/open-campus/web/
   ```

   `EXPO_PUBLIC_OPEN_CAMPUS_SERVICE` 必须与 `OPEN_CAMPUS_PUBLIC_URL` 一致，不要用默认的 localhost 地址构建。构建前可用 `EXPO_PUBLIC_OPEN_CAMPUS_SUPPORT_EMAIL` 设置站内帮助页显示的公开联系邮箱。

3. 安装并编辑配置：

   ```bash
   install -d -m 0750 /etc/open-campus
   install -m 0600 deploy/closed/server.env.example /etc/open-campus/server.env
   install -m 0644 deploy/closed/nginx.conf /etc/open-campus/nginx.conf
   install -m 0644 ../campus-sync/sources.toml /etc/open-campus/sources.toml
   ```

   `server.env` 填公共地址、域名和密钥；`sources.toml` 的 `domain`/`public_url` 要与服务端一致，两个服务共用同一份 `server.env`。

4. 安装并启动单元：

   ```bash
   install -m 0644 deploy/closed/systemd/*.service /etc/systemd/system/
   systemctl daemon-reload
   systemctl enable --now open-campus.service
   systemctl enable --now open-campus-edge.service
   systemctl enable --now campus-sync.service
   ```

   启动顺序是 API → edge → sync；`campus-sync` 已声明 `After=` 和 `Requires=open-campus.service`。两个服务共享 `/var/lib/open-campus`；外部媒体只由 `campus-sync` 写入，API 只写本地上传的 Blob。

## 账号邮件

找回密码、邮箱验证和账号删除确认通过 Resend 发送。在 `server.env` 中配置 `OPEN_CAMPUS_MAIL_FROM` 和 `OPEN_CAMPUS_RESEND_API_KEY`；未配置 Resend 时可用 `OPEN_CAMPUS_SENDMAIL` 指向本地 sendmail 兼容程序。Resend 通过 `curl` 调用，默认从 `PATH` 查找，也可用 `OPEN_CAMPUS_CURL` 指定绝对路径。

`open-campus.service` 默认通过 `IPAddressDeny=any` 禁止所有非回环出网。Podman 部署中 API 只在 `open-campus-private` 内部网络，应把 `OPEN_CAMPUS_RESEND_URL` 指向 edge 的 `/resend/` 中继（`http://open-campus-edge:8081/resend/emails`），不需要给 API 放行出网。使用 systemd 直部 API 时，需要给 `open-campus.service` 增加仅放行 Resend 的 drop-in，或在同机运行独立的本机邮件中继并让 API 只访问回环。不要把 API 的出网限制整体移除；改完后同步调整 `verify.sh` 的边界断言。

## 验证

```bash
cd deploy/closed
./verify.sh
```

`verify.sh` 检查单元语法、地址过滤、nginx 回环反代和共享密钥，并在装有 `nft` 时校验 nftables。启动后确认：

```bash
systemctl show open-campus.service -p IPAddressDeny -p IPAddressAllow
systemd-analyze security open-campus.service
```

API 访问非回环地址会失败，`campus-sync` 会成功；应用层没有代理或回源兜底。

## 登录可见与邀请制

生产环境在 `/etc/open-campus/server.env` 中开启两项开关：

- `OPEN_CAMPUS_REQUIRE_LOGIN=on`：启用全站登录墙，除登录/注册/身份解析/迁移申诉等白名单路径外，匿名请求统一返回 `401 AuthRequired`，`/blobs/*` 走会话 Cookie 或 Bearer 鉴权。
- `OPEN_CAMPUS_INVITE_REQUIRED=on`：新账号注册及迁移创建/升级本地账号（`claim_upgrade` / `claim_separate`）必须提供有效邀请码，单次使用、30 天过期、可撤销；已有账号全部保留（grandfather），`claim_merge` 与 `opt_out` 不受邀请码限制，登录不受影响。

`OPEN_CAMPUS_REQUIRE_LOGIN=off` 与 `OPEN_CAMPUS_INVITE_REQUIRED=off` 仅用于本地开发和自动化测试，不要在生产环境关闭。

- **管理员命令行签发与管理邀请码**：不再提供 HTTP 管理发码接口，统一在服务端本机或容器内通过 CLI 管理（管理员不受普通用户的每月 2 个配额限制，单次最多 100 个，所有签发与撤销操作写入 `invite_audit_log`）：

  ```bash
  ./scripts/invites.sh issue --count 5 --note "2026-fall-batch"
  ./scripts/invites.sh list --status active
  ./scripts/invites.sh revoke --prefix OC-XXXX --reason "manual_revoke"
  ```

- **普通用户邀请管理**：已登录用户可在 `/settings/invite-codes` 查看当月配额（每自然月 UTC+8 最多 2 个，不累积）、生成邀请码与撤销未使用的个人邀请码（无法撤销已过期或管理员签发的码）。

## 站内视频

安装带 H.264/AAC 编码支持的 FFmpeg 和 ffprobe。系统默认从 `/usr/bin` 找到两个程序，也可以在 API 环境中设置 `OPEN_CAMPUS_FFMPEG` 和 `OPEN_CAMPUS_FFPROBE` 的绝对路径。API 进程使用 Blob 目录中的 `.video-jobs` 保存分片和转码临时文件，容量规划需覆盖同时进行的上传和转码。两个程序继承 API 的回环限制。

## 原生推送

站内通知不依赖推送服务。要启用系统通知，使用 Go 在 `push-relay/` 下构建，并将二进制安装为 `/usr/local/bin/open-campus-push-relay`。

```bash
(cd push-relay && go build -trimpath -o /tmp/open-campus-push-relay .)
install -m 0755 /tmp/open-campus-push-relay /usr/local/bin/open-campus-push-relay
useradd --system --user-group --shell /usr/sbin/nologin open-campus-push
install -m 0600 deploy/closed/push.env.example /etc/open-campus/push.env
```

将同一个至少 32 字节的随机 `OPEN_CAMPUS_PUSH_WORKER_TOKEN` 分别配置到 `/etc/open-campus/push.env` 和 API 专用的 `/etc/open-campus/push-api.env`。给 `open-campus.service` 添加 `EnvironmentFile=/etc/open-campus/push-api.env` 的 `[Service]` drop-in。匹配客户端应用 ID，填写至少一个平台的签名密钥配置。密钥文件由 `open-campus-push` 可读，API 和同步用户不需要读取权限。

原生客户端构建时设置 `EXPO_PUBLIC_OPEN_CAMPUS_PUSH=true`。Android 构建通过 `OPEN_CAMPUS_GOOGLE_SERVICES_FILE` 读取与中继服务账号同属一个 Firebase 项目的客户端配置文件。iOS 使用具备推送权限的签名包，开发 APNs 签名配合 `OPEN_CAMPUS_APNS_SANDBOX=true`，生产签名使用生产端点。安装后在真机授权，检查普通通知、私信和审核收件箱。推送只包含便于应用导航的标识和通用文案。设备退出、过期或已被服务商注销时，相关队列会清除。 [Expo 直连 FCM 与 APNs](https://docs.expo.dev/push-notifications/sending-notifications-custom/)

```bash
systemctl daemon-reload
systemctl restart open-campus.service
systemctl enable --now open-campus-push.service
```

`/internal/push/` 只由本机中继调用，edge 返回 404。只有启用的中继使用提供商出站，API 的回环限制继续生效。

## nftables 兜底

两个 nftables 文件按 UID 阻断非回环出站，属于可选纵深防御，不能放宽 systemd 过滤。`social-app/bskyweb` 不在部署路径；重新启用时要保持同等 CSP。
