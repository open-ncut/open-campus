# Open Campus

基于 [`Bluesky`](https://github.com/bluesky-social/social-app) 的轻量校园社交软件。

后端用 [`dlxy-reader`](https://github.com/open-ncut/dlxy-reader) 自动同步校圈帖子，用 [`xym-reader`](https://github.com/open-ncut/xym-reader) 同步校园喵帖子，并用 `source = 'dlxy'` / `source = 'xym'` 做数据隔离。

## 目录结构

- `server/`：Rust 后端（兼容 ATProto XRPC）和校圈 / 校园喵同步任务
- `social-app/`：Web 前端（git submodule）
- `scripts/dev.sh`：一键启动前后端

## 快速启动

```bash
git clone --recursive https://github.com/open-ncut/open-campus.git
cd open-campus && just setup && just dev
```

常用命令：`just server` / `just web` 单独启动、`just check` 代码检查、`just test` 测试、`just build` 打包、`just sync` / `just sync-xym` 手动同步、`just e2e-live-xym` 真实校园喵同步 E2E。

## 调试接口

- 健康检查：`GET /health`
- 手动同步校圈：`POST /admin/sync/dlxy?pages=2`
- 手动同步校园喵：`POST /admin/sync/xym?pages=2`
- 校圈同步状态：`GET /admin/sync/status`
- 校园喵同步状态：`GET /admin/sync/xym/status`
- 两个来源合并状态：`GET /admin/sync/status/all`
- 校园喵 Feed：`GET /xrpc/app.bsky.feed.getFeed?feed=at://<did>/app.bsky.feed.generator/xym`

默认地址为 `http://localhost:3000`。

## 后端环境变量

| 变量 | 默认值 | 说明 |
| :--- | :--- | :--- |
| `OPEN_CAMPUS_PORT` | `3000` | 端口 |
| `OPEN_CAMPUS_PUBLIC_URL` | `http://localhost:3000` | 对外地址 |
| `OPEN_CAMPUS_DOMAIN` | `campus.local` | 默认域名后缀 |
| `OPEN_CAMPUS_ADMIN_TOKEN` | 未设置 | `/admin/sync/*` 的 Bearer token；未设置时无鉴权 |
| `OPEN_CAMPUS_DLXY_ENABLED` | `true` | 开启校圈自动同步 |
| `OPEN_CAMPUS_DLXY_INTERVAL_SECS` | `300` | 校圈同步间隔（秒） |
| `OPEN_CAMPUS_DLXY_INITIAL_PAGES` | `2` | 启动时首次同步页数 |
| `OPEN_CAMPUS_DLXY_SCHOOL_ID` | `12` | 校圈学校 ID |
| `OPEN_CAMPUS_XYM_ENABLED` | `true` | 开启校园喵自动同步 |
| `OPEN_CAMPUS_XYM_INTERVAL_SECS` | `300` | 校园喵同步间隔（秒） |
| `OPEN_CAMPUS_XYM_INITIAL_PAGES` | `2` | 启动时首次同步页数 |
| `OPEN_CAMPUS_XYM_SCHOOL_ID` | `1` | 校园喵 `school_id`（见 xym-reader 文档） |

