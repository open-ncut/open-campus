# Podman 容器化部署

推荐使用 **Podman + Quadlet（systemd 容器单元）+ Caddy（自动 HTTPS）** 部署。镜像在本地直接构建，不依赖 GHCR。

## 隔离拓扑

```text
公网 HTTPS (:443) ──> Caddy ──> 127.0.0.1:18081 ──> open-campus-edge (nginx Web + 反代 + /resend/ 邮件中继)
                                                      ├── open-campus-front（前台网络）
                                                      └── open-campus-private（Internal=true，无公网出站路由）
                                                            └── open-campus-api (Rust XRPC + SQLite + /admin/ui/)
                                                                  │
                                                           open-campus-data 共享卷 (/var/lib/open-campus)
                                                                  │
                                                            open-campus-sync (采集校园源并落盘本地 CID Blob)
```

## 方式一：工作区 SSH 一键初始化新服务器（最快）

在包含 `server-ops/` 的顶层工作区执行一条命令，即可自动安装依赖、配置 Quadlet 与随机密钥、签发 HTTPS 证书并直传上线：

```bash
OPEN_CAMPUS_SSH_HOST=root@203.0.113.10 \
OPEN_CAMPUS_DOMAIN=campus.example.edu \
OPEN_CAMPUS_PUBLIC_URL=https://campus.example.edu \
  just bootstrap --issue-invite
```

日常更新执行 `just staging`（预发验收）与 `just deploy`（生产增量发布）。

## 方式二：仅使用 `open-campus` 单仓手动部署

### 1. 构建镜像

```bash
export OPEN_CAMPUS_PUBLIC_URL=https://campus.example.edu
export OPEN_CAMPUS_DOMAIN=campus.example.edu
just podman-build prod
just podman-smoke prod
```

### 2. 配置密钥与采集源

```bash
sudo install -d -m 0750 /etc/open-campus
sudo install -m 0600 deploy/closed/server.env.example /etc/open-campus/server.env
sudo install -m 0644 crates/campus-sync/sources.example.toml /etc/open-campus/sources.toml
```

- 编辑 `/etc/open-campus/server.env`：设置 `OPEN_CAMPUS_HOST=0.0.0.0`、`OPEN_CAMPUS_PUBLIC_URL`、`OPEN_CAMPUS_DOMAIN`；用 `openssl rand -hex 32` 分别填入 `OPEN_CAMPUS_JWT_SECRET`、`OPEN_CAMPUS_KEY_SECRET`、`OPEN_CAMPUS_ADMIN_TOKEN`；保持 `OPEN_CAMPUS_REQUIRE_LOGIN=on`、`OPEN_CAMPUS_INVITE_REQUIRED=on`；配 Resend 邮件时将 `OPEN_CAMPUS_RESEND_URL` 设为 `http://open-campus-edge:8081/resend/emails`。
- 编辑 `/etc/open-campus/sources.toml`：将 `[storage]` 的 `public_url` 与 `domain` 改为相同域名。

### 3. 启动隔离容器与 Caddy

```bash
podman network create --internal --subnet 10.89.0.0/24 open-campus-private
podman network create open-campus-front
podman volume create open-campus-data

podman run -d --name open-campus-api --restart unless-stopped \
  --cap-drop=all --security-opt=no-new-privileges \
  --network open-campus-private:ip=10.89.0.10,alias=open-campus-api --add-host open-campus-edge:10.89.0.50 \
  --env-file /etc/open-campus/server.env \
  --health-cmd 'curl -fsS http://127.0.0.1:3000/health' --health-interval 30s --health-timeout 3s \
  -v open-campus-data:/var/lib/open-campus localhost/open-campus-server:prod

podman run -d --name open-campus-edge --restart unless-stopped \
  --cap-drop=all --security-opt=no-new-privileges \
  --network open-campus-front --network open-campus-private:ip=10.89.0.50,alias=open-campus-edge \
  -p 127.0.0.1:18081:8080 localhost/open-campus-edge:prod

podman run -d --name open-campus-sync --restart unless-stopped \
  --cap-drop=all --security-opt=no-new-privileges \
  --network open-campus-front --env-file /etc/open-campus/server.env \
  -v open-campus-data:/var/lib/open-campus -v /etc/open-campus/sources.toml:/etc/open-campus/sources.toml:ro,Z \
  localhost/open-campus-sync:prod daemon --incremental --config /etc/open-campus/sources.toml \
  --db /var/lib/open-campus/open-campus.db --blob-dir /var/lib/open-campus/blobs
```

宿主机 Caddy 配置 `campus.example.edu { reverse_proxy 127.0.0.1:18081 }`，随后验证并初始化首个管理员：

```bash
curl -fsS http://127.0.0.1:18081/health
podman exec open-campus-api open-campus-server invites issue --count 5 --note "bootstrap"
# 网页注册首个账号后，将其 DID 设为后台管理员（后台访问见 docs/ops.md）：
podman exec open-campus-api open-campus-server admin add did:plc:<你的DID> --note "owner"
```

（可选原生推送：准备 `/etc/open-campus/push.env` 与密钥后，以 `--network container:open-campus-edge` 运行 `localhost/open-campus-push-relay:prod`。）
