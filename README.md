# Open Campus

基于 [`bluesky-social/social-app`](https://github.com/bluesky-social/social-app) 定制的最小可用校园社交软件，后端采用自研轻量 **Rust (Axum + SQLite)** ATProto XRPC 服务，并原生集成 [`open-ncut/dlxy-scrape`](https://github.com/open-ncut/dlxy-scrape)（`dlxy-reader`）作为校圈数据源。

## 目录结构

- `server/` — Rust (Axum + SQLite) ATProto 兼容 XRPC 后端与 `dlxy-reader` 增量同步器
- `social-app/` — [`open-ncut/social-app`](https://github.com/open-ncut/social-app)（定制后的 `bluesky-social/social-app` Web 客户端，git submodule）
- `scripts/dev.sh` — 一键同时启动后端与 Web 前端

## 快速启动

```bash
git clone --recursive https://github.com/open-ncut/open-campus.git
cd open-campus
just dev
# 或直接运行 ./scripts/dev.sh
```

常用开发命令（通过 `just` 查看全部 `just --list`）：

- `just dev` — 同时启动 Rust 后端与 Web 开发服务器
- `just server` / `just web` — 分别启动后端或前端
- `just check` — 运行 Rust `fmt` + `clippy -D warnings` 与 Web TypeScript 检查
- `just test` — 运行后端测试
- `just build` — 构建后端与 Web 静态包
- `just sync` / `just sync-status` — 手动触发或查看 `dlxy-scrape` 同步状态

## 常用接口与调试

- 健康检查：`GET http://localhost:3000/health`
- 手动触发校圈同步：`POST http://localhost:3000/admin/sync/dlxy?pages=2`
- 查看同步状态：`GET http://localhost:3000/admin/sync/status`
- 服务描述：`GET http://localhost:3000/xrpc/com.atproto.server.describeServer`

## 环境变量（后端）

| 变量 | 默认值 | 说明 |
| :--- | :--- | :--- |
| `OPEN_CAMPUS_PORT` | `3000` | 监听端口 |
| `OPEN_CAMPUS_PUBLIC_URL` | `http://localhost:3000` | 对外访问地址（用于生成图片/Blob URL） |
| `OPEN_CAMPUS_DOMAIN` | `campus.local` | 默认用户 Handle 后缀 |
| `OPEN_CAMPUS_DLXY_ENABLED` | `true` | 是否启用 `dlxy-scrape` 自动同步 |
| `OPEN_CAMPUS_DLXY_INTERVAL_SECS` | `300` | 增量同步间隔（秒） |
| `OPEN_CAMPUS_DLXY_SCHOOL_ID` | `12` | 哆啦校园学校 ID |
