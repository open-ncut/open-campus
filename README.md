# Open Campus

基于 [`Bluesky`](https://github.com/bluesky-social/social-app) 的轻量校园社交软件。

后端用 [`dlxy-reader`](https://github.com/open-ncut/dlxy-reader) 自动同步校圈帖子。

## 目录结构

- `server/`：Rust 后端（兼容 ATProto XRPC）和校圈同步任务
- `social-app/`：Web 前端（git submodule）
- `scripts/dev.sh`：一键启动前后端

## 快速启动

```bash
git clone --recursive https://github.com/open-ncut/open-campus.git
cd open-campus && just dev
```

常用命令：`just server` / `just web` 单独启动、`just check` 代码检查、`just test` 测试、`just build` 打包、`just sync` 手动同步。

## 调试接口

- 健康检查：`GET /health`
- 手动同步：`POST /admin/sync/dlxy?pages=2`
- 同步状态：`GET /admin/sync/status`

默认地址为 `http://localhost:3000`。

## 后端环境变量

| 变量 | 默认值 | 说明 |
| :--- | :--- | :--- |
| `OPEN_CAMPUS_PORT` | `3000` | 端口 |
| `OPEN_CAMPUS_PUBLIC_URL` | `http://localhost:3000` | 对外地址 |
| `OPEN_CAMPUS_DOMAIN` | `campus.local` | 默认域名后缀 |
| `OPEN_CAMPUS_DLXY_ENABLED` | `true` | 开启自动同步 |
| `OPEN_CAMPUS_DLXY_INTERVAL_SECS` | `300` | 同步间隔（秒） |
| `OPEN_CAMPUS_DLXY_SCHOOL_ID` | `12` | 学校 ID |

