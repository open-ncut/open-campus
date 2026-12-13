# Open Campus

基于 [Bluesky `social-app`](https://github.com/bluesky-social/social-app) 定制的封闭式校园社交平台（全站登录可见、邀请制准入、媒体本地化、API 无外网隔离）。

## 目录结构

- `server/`：Rust 后端（兼容 ATProto 的 XRPC 服务、SQLite、内嵌 `/admin/ui/` 管理后台）
- `social-app/`：Expo Web / iOS / Android 客户端
- `crates/`：`campus-core`（共享协议与基础库）、`campus-sync`（多校同步与图片本地化）、`dlxy-reader`（哆啦校圈）、`xym-reader`（校园喵）
- `push-relay/`：Go APNs / FCM 独立推送中继
- `deploy/`：容器化（[`deploy/podman/`](deploy/podman/README.md)）与原生 systemd（[`deploy/closed/`](deploy/closed/README.md)）部署配置

## 快速开始

环境要求：Rust stable、Node.js `24.22.1`（`.nvmrc`）、pnpm `12.16.1`、`just`、Python 3（可选 `ffmpeg` 视频转码、`go 1.26` 推送中继）。

```bash
just dev                        # 启动后端 (:3000) + Web (:8081)，首次自动安装依赖与 pre-push 钩子
just sync --pages 1             # 拉取 1 页校园动态与图片到本地 SQLite + server/data/blobs
just admin add <did>            # 将本地账号设为管理员，访问 http://localhost:3000/admin/ui/login
just quick                      # 快速检查（默认 server，可选 web / rust / campus-core / campus-sync / push-relay）
just ci                         # 提交前完整本地门禁（封闭检查 + Lint/Clippy + 单测 + 隔离冒烟）
```

运行 `just` 查看常用命令。

## 服务器部署

- **Podman + Caddy（推荐）**：见 [`deploy/podman/README.md`](deploy/podman/README.md)（配合上层工作区 `just bootstrap` 可对新服务器一键初始化并直传上线）。
- **原生 systemd + nginx**：见 [`deploy/closed/README.md`](deploy/closed/README.md)。

## 文档

- [本地开发与环境变量](docs/development.md)
- [账号治理与后台运维](docs/ops.md)（邀请码、网页管理后台 SSH 隧道、可信认证者）
- [版本与发布流程](docs/release.md)（Android 离线签名与服务端预发/生产发布）
- [参与贡献与封闭红线](CONTRIBUTING.md)
