# 参与贡献

本仓库为单一仓库（Monorepo），客户端 `social-app/` 已直接内联在仓库中。

## 环境与初始化

- Rust stable（edition 2024）、Node.js `24.22.1`、pnpm `12.16.1`、`just`、Python 3；改 `push-relay/` 需 Go `1.26`。
- 首次克隆后运行 `just setup`（或直接 `just dev`），会自动安装前端依赖、编译多语言并挂载 `.git/hooks/pre-push` 增量门禁。

## 检查命令

`git push` 时 `scripts/pre-push.sh` 会按改动目录自动触发对应模块的检查与单测（临时跳过可用 `SKIP_CI=1 git push`）：

| 命令 | 用途 |
| :--- | :--- |
| `just quick [模块]` | 秒级静态检查（默认 `server`，可选 `web`、`rust`、`campus-core`、`campus-sync`、`push-relay`） |
| `just test` | 运行全仓 Rust 单测与前端核心单测 |
| `just ci` | 全量门禁：`check` + `test` + 临时隔离后端 HTTP XRPC 冒烟测试 |

## 三条封闭红线（门禁自动拦截）

1. **后端零出网依赖**：`open-campus-server` 禁止引入 `reqwest`、`campus-sync`、采集库或外部 `git+` 依赖（`scripts/check-closed-server.sh`）。
2. **前端零外链泄露**：外部媒体一律拒绝直连（仅走同源 `/blobs/<cid>`），禁止残留第三方埋点、CDN 或上游品牌域名（`scripts/check-closed-web.sh`、`scripts/check-brand-links.sh`）。
3. **零密钥与运行时数据入库**：禁止提交 token、密码、keystore 或 `server/data/` 数据库文件。

## 提交规范

从 `main` 切分支（`feat/*`、`fix/*`、`docs/*`、`chore/*`），遵循 [Conventional Commits](https://www.conventionalcommits.org/)（如 `feat(server): ...`、`fix(web): ...`），一个提交只做一件事。安全漏洞请按 [组织安全说明](https://github.com/open-ncut/.github/blob/main/SECURITY.md) 私下上报。
