# 原生 systemd 封闭部署

不使用容器时的宿主机部署方案：API 通过 systemd `IPAddressDeny=any` + `IPAddressAllow=localhost` 锁死在回环网络，`nginx` 对外反代，`campus-sync` 独立采集上游校园源（可选 `nftables` 按 UID 二次阻断出站）。

## 安装步骤

1. **创建系统账号与共享组**
   ```bash
   groupadd --system open-campus && groupadd --system open-campus-edge
   useradd --system --gid open-campus --home /var/lib/open-campus --shell /usr/sbin/nologin open-campus
   useradd --system --gid open-campus --home /var/lib/open-campus --shell /usr/sbin/nologin campus-sync
   useradd --system --gid open-campus-edge --home /var/lib/open-campus-edge --shell /usr/sbin/nologin open-campus-edge
   ```

2. **按站点域名编译并安装产物**
   ```bash
   export OPEN_CAMPUS_PUBLIC_URL=https://campus.example.edu
   export OPEN_CAMPUS_DOMAIN=campus.example.edu
   export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE=https://campus.example.edu
   just release

   install -m 0755 target/release/open-campus-server /usr/local/bin/open-campus-server
   install -m 0755 target/release/campus-sync /usr/local/bin/campus-sync
   install -d -m 0755 /srv/open-campus/web && cp -a social-app/dist/. /srv/open-campus/web/
   ```

3. **准备配置与密钥**
   ```bash
   install -d -m 0750 /etc/open-campus
   install -m 0600 deploy/closed/server.env.example /etc/open-campus/server.env
   install -m 0644 deploy/closed/nginx.conf /etc/open-campus/nginx.conf
   install -m 0644 crates/campus-sync/sources.example.toml /etc/open-campus/sources.toml
   ```
   编辑 `/etc/open-campus/server.env` 填入域名、`openssl rand -hex 32` 随机密钥，保持 `OPEN_CAMPUS_HOST=127.0.0.1`、`OPEN_CAMPUS_REQUIRE_LOGIN=on`、`OPEN_CAMPUS_INVITE_REQUIRED=on`；同步修改 `sources.toml` 的 `public_url` 与 `domain`。（视频转码需本机安装 `ffmpeg` / `ffprobe`；邮件发信需配置本机回环邮件中继或 `OPEN_CAMPUS_SENDMAIL`。）

4. **校验出网边界并启动服务**
   ```bash
   ./deploy/closed/verify.sh
   install -m 0644 deploy/closed/systemd/*.service /etc/systemd/system/
   systemctl daemon-reload
   systemctl enable --now open-campus.service open-campus-edge.service campus-sync.service
   ```

5. **签发首批邀请码与添加管理员**
   参见 [账号治理与后台运维](../../docs/ops.md)。

## 可选：原生系统推送 (`push-relay`)

```bash
(cd push-relay && go build -trimpath -o /usr/local/bin/open-campus-push-relay .)
useradd --system --user-group --shell /usr/sbin/nologin open-campus-push
install -m 0600 deploy/closed/push.env.example /etc/open-campus/push.env
```

在 `push.env` 与 `server.env` 中配置相同的 32 字节 `OPEN_CAMPUS_PUSH_WORKER_TOKEN` 并填写 APNs/FCM 密钥路径，原生端构建时开启 `EXPO_PUBLIC_OPEN_CAMPUS_PUSH=true`，随后执行 `systemctl enable --now open-campus-push.service`。
