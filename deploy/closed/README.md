# 封闭部署

本目录提供可直接安装的出网隔离方案：API 只监听回环，edge 对外，`campus-sync` 是唯一能出网的单元。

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
                                                （唯一允许出网）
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

2. 按公开地址构建 Web，并安装二进制：

   ```bash
   export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE=https://campus.example.edu
   export EXPO_PUBLIC_OPEN_CAMPUS_DID=did:web:campus.example.edu
   export EXPO_PUBLIC_PLC_DIRECTORY_URL=https://campus.example.edu/plc
   export OPEN_CAMPUS_PUBLIC_URL=https://campus.example.edu

   cd social-app
   pnpm install --frozen-lockfile
   pnpm intl:compile
   pnpm build-web
   cd ..

   cargo build --release --manifest-path server/Cargo.toml
   cargo build --release --manifest-path ../campus-sync/Cargo.toml

   install -m 0755 server/target/release/open-campus-server /usr/local/bin/open-campus-server
   install -m 0755 ../campus-sync/target/release/campus-sync /usr/local/bin/campus-sync
   install -d -m 0755 /srv/open-campus/web
   cp -a social-app/dist/. /srv/open-campus/web/
   ```

   `EXPO_PUBLIC_OPEN_CAMPUS_SERVICE` 必须与 `OPEN_CAMPUS_PUBLIC_URL` 一致，不要用默认的 localhost 地址构建。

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

## nftables 兜底

两个 nftables 文件按 UID 阻断非回环出站，属于可选纵深防御，不能放宽 systemd 过滤。`social-app/bskyweb` 不在部署路径；重新启用时要保持同等 CSP。
