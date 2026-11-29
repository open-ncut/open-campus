# Open Campus

基于 [`Bluesky`](https://github.com/bluesky-social/social-app) 的轻量校园社交软件。

后端为纯 ATProto XRPC 服务，外部校园源（哆啦校圈、校园喵及可选多高校）与图片本地化统一由独立工具 [`campus-sync`](../campus-sync/README.md) 同步写入共享 SQLite 与 `blobs/` 目录。

## 目录结构

- `server/`：Rust 后端（兼容 ATProto XRPC，自动读取 `sync_sources` 暴露多校可选 Feed）
- `social-app/`：Web 前端（git submodule）
- `scripts/dev.sh`：一键启动前后端

## 媒体封闭策略

- open-campus 不再提供 `/proxy/image`，不会在运行时访问任何外部图床；只从本地 `/blobs/<cid>` 提供媒体。
- 外部图片、头像与校徽只能由 `campus-sync` 下载、校验并写入本地 Blob；数据库只保存 CID 或本地 Blob 引用。
- 下载失败时媒体会被丢弃或显示占位，不会回退到原始外链。
- 旧数据库升级顺序：
  ```bash
  just sync-backfill --dry-run
  just sync-backfill
  just audit
  ```
  其中 `sync-backfill` 会下载历史外链，`audit` 必须返回 0 个外链/缺失引用。
- 迁移认领评论由 `campus-sync` 在同步时写入 `claim_verifications`，后端只读本地验证结果。

## 前端封闭模式

前端默认运行在封闭模式：

- `EXPO_PUBLIC_OPEN_CAMPUS_CLOSED` 未设置或不为 `false`/`0` 时为开启；生产不需要设置。
- 统一守卫位于 `social-app/src/lib/media/localAsset.ts`，只允许：
  - 同源 `/blobs/<cid>`（以及配置服务上的同源绝对 Blob URL）
  - `cid:<cid>` / 裸 CID（重写为本地 Blob URL）
  - 本地上传预览使用的 `file:`、`blob:`、`data:image/*`、`data:video/*`
- 所有外部 `http(s)` 图片、视频、poster、头像、横幅、favicon 都会被拒绝；组件显示占位而不是回源。
- Web 入口 `social-app/public/index.html` 带严格 CSP：`script-src 'self'`、`img-src 'self' blob: data:`、`connect-src 'self'`（仅额外允许 loopback 供本地 Expo + Rust 开发）、`frame-src 'none'`、`object-src 'none'`。主题初始化脚本已外置为 `/theme-init.js`，不再使用内联脚本。
- 封闭模式关闭：cardyb 链接元数据/favicon、GIF 搜索、`video.bsky.app` 上传与外部播放器、`embed.bsky.app` 脚本、go.bsky.app 短链/安全检查、GrowthBook、指标上报、Sentry、IP 地理定位、Live Events 与 App Config 远程配置。`CHAT_SERVICE` 指向本地服务，不会直连 `api.bsky.chat`。
- 外链卡片与普通链接文本仍显示；只有用户显式点击时才打开浏览器，不会自动请求缩略图、favicon 或 iframe。

静态检查：

```bash
cd open-campus
./scripts/check-closed-web.sh
```

该脚本会拒绝生产前端中的 `cdn.bsky.app`、`cardyb.bsky.app`、`gifs.bsky.app`、`video.bsky.app`、`ogcard.cdn.bsky.app`、`/proxy/image`，并检查 CSP 与内联脚本。它已接入 `just check` 和 `.github/workflows/ci.yml`。

## 封闭部署 / 出网隔离

生产 Web 构建必须在构建时把公开地址写进 bundle，并与服务端 `OPEN_CAMPUS_PUBLIC_URL` 完全一致：

```bash
export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE=https://campus.example.edu
export EXPO_PUBLIC_OPEN_CAMPUS_DID=did:web:campus.example.edu
export EXPO_PUBLIC_PLC_DIRECTORY_URL=https://campus.example.edu/plc
export OPEN_CAMPUS_PUBLIC_URL=https://campus.example.edu
cd social-app
pnpm intl:compile
pnpm build-web
```

不要用默认的 `http://localhost:3000` 构建生产包：API、PLC、Blob 都会指向用户机器，且 `connect-src 'self'` 会拦截。`EXPO_PUBLIC_OPEN_CAMPUS_DID` 与 `EXPO_PUBLIC_PLC_DIRECTORY_URL` 按实际域名设置。

`deploy/closed/` 提供可直接安装的 systemd 方案，而不是仅文档约定：

- `systemd/open-campus.service`：API 绑定 `127.0.0.1`，`IPAddressAllow=localhost` + `IPAddressDeny=any`，由内核 cgroup/eBPF 阻断所有非 loopback 出网与入站；只有本机 edge 能访问。
- `systemd/open-campus-edge.service` + `nginx.conf`：edge 监听公网端口，静态托管 Expo `dist/`，并把 `/xrpc/`、`/blobs/`、`/plc/`、`/health` 反代到 `127.0.0.1:3000`。edge 必须接受公网入站，而 systemd 的 IP 过滤同时作用于出入站，因此 edge 不能使用 `IPAddressDeny`；提供可选的 `nftables-open-campus-edge.nft` 只阻断其非 loopback 出站。
- `systemd/campus-sync.service`：唯一允许外网抓取的应用单元（无 egress 限制），负责所有外网抓取，并写入共享 SQLite 与 `blobs/`。它与 open-campus 共同加载 `/etc/open-campus/server.env`，必须使用同一组 `OPEN_CAMPUS_JWT_SECRET` / `OPEN_CAMPUS_KEY_SECRET`；`sources.toml` 的 `[storage] domain` 必须等于 `OPEN_CAMPUS_DOMAIN`，`public_url` 必须等于 `OPEN_CAMPUS_PUBLIC_URL`。
- 数据边界：`/var/lib/open-campus/open-campus.db`、`/var/lib/open-campus/blobs/` 由两个服务共享。外部资产只能由 campus-sync 下载/校验后写入；open-campus 只写本地用户上传的 Blob，从不抓取外部媒体。
- 启动顺序：`open-campus.service` → `open-campus-edge.service` → `campus-sync.service`。`campus-sync` 声明 `After=open-campus.service`，避免首次启动时数据库尚未初始化。
- 可选 `nftables-open-campus.nft` 为不使用 systemd 地址过滤的部署提供 UID 级兜底；它不是主方案。

验证（无需 root，不启动服务）：

```bash
cd open-campus/deploy/closed
./verify.sh
```

该脚本执行 `systemd-analyze verify`，并断言 open-campus 的 `IPAddressDeny=any`、`IPAddressAllow=localhost`、campus-sync 无同类限制、edge 不使用会阻断公网入站的地址过滤，以及 nginx 只反代 loopback；安装了 `nft` 时额外执行两个 nftables 文件的 `nft -c -f`。

`social-app/bskyweb/templates/base.html` 是旧 Go Web 壳，不在 open-campus 当前部署路径（当前由 edge 直接托管 Expo 导出）；其中 CSP 与主题脚本也已同步，若未来重新启用必须保持同等封闭。

open-campus 进程内没有“失败后回源”或“代理兜底”路径：外链抓取失败时只有丢弃/占位。

## 快速启动

```bash
git clone --recursive https://github.com/open-ncut/open-campus.git
cd open-campus
just dev   # 首次运行会自动安装依赖并编译多语言资源
```

运行 `just` 可查看全部命令。常用：`just server` / `just web` 单独启动；`just sync` / `just watch` / `just status` / `just schools` 同步与管理校园源（首次同步会自动生成 `../campus-sync/sources.toml`）；`just sync-backfill` / `just audit` 迁移旧媒体并检查封闭性；`just check` / `just test` / `just e2e --with-dlxy --with-xym` / `just build` 检查、测试与打包。

## 调试接口

- 健康检查：`GET /health`
- 哆啦校圈同步状态：`GET /admin/sync/status`
- 校园喵同步状态：`GET /admin/sync/xym/status`
- 全部来源合并状态：`GET /admin/sync/status/all`
- 校园喵 Feed：`GET /xrpc/app.bsky.feed.getFeed?feed=at://<did>/app.bsky.feed.generator/xym`

默认地址为 `http://localhost:3000`。

## 后端环境变量

| 变量 | 默认值 | 说明 |
| :--- | :--- | :--- |
| `OPEN_CAMPUS_PORT` | `3000` | 端口 |
| `OPEN_CAMPUS_PUBLIC_URL` | `http://localhost:3000` | 对外地址 |
| `OPEN_CAMPUS_DOMAIN` | `campus.local` | 默认域名后缀 |
| `OPEN_CAMPUS_DLXY_SCHOOL_ID` | `12` | 默认哆啦校圈学校 ID（北方工业大学） |
| `OPEN_CAMPUS_XYM_SCHOOL_ID` | `3` | 默认校园喵 `school_id`（北方工业大学） |

