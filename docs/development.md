# 本地开发

## 项目结构

- `server/`：Rust 后端，兼容 ATProto XRPC。
- `social-app/`：Expo Web 前端（git submodule）。
- `scripts/`：开发、检查与 E2E 脚本。
- `deploy/closed/`：生产部署配置与验证脚本。

## 常用命令

| 命令 | 作用 |
| :--- | :--- |
| `just dev` | 启动后端和 Web，首次自动安装依赖 |
| `just server` / `just web` | 只启动后端 / 前端 |
| `just check` | 封闭策略、部署边界、Rust 格式/Clippy、Oxlint 与 TypeScript 检查 |
| `just test` / `just ci` | 后端与前端核心单测 / 全量本地 CI（含隔离冒烟测试） |
| `just smoke-isolated` / `just e2e` | 隔离后端 XRPC 冒烟 / 全栈 E2E（可加 `--with-dlxy --with-xym`） |
| `just build` / `just release` | 开发构建 / 生产构建（Release 二进制 + Web 静态包 + 校验） |
| `just test-local` / `just update-readers` | 联调本地 `../dlxy-reader`、`../xym-reader` / 更新锁文件 |
| `just sync` / `just watch` | 同步一次 / 持续同步校园源 |

在组织根目录可以按改动范围运行检查和测试。

| 正在改什么 | 随手检查 | 定向测试 |
| --- | --- | --- |
| Rust 后端 | `just quick` | `just test-server end_to_end_xrpc_mvp_flow` |
| Web | `just quick web` | `just test-web src/lib/media/__tests__/localAsset.test.ts` |
| 采集库或同步器 | `just quick campus-sync`（也支持两个 reader 仓库名） | `just test campus-sync` |

跨仓联调用 `just test-local`，提交前用 `just ci`。

Cargo 1.91 及以上在组织工作区的 `target/cargo-build/` 复用中间产物，各仓的可执行文件仍放在各自的 `target/`。Web 类型检查会复用上次结果。`just setup` 会按需编译翻译，调试 Metro 缓存问题时用 `just web --clear`。

`just dev` 会自动停掉本项目遗留的旧实例；端口被其他程序占用时会直接报错。

## 调试接口

- `GET /health`：健康检查
- `GET /admin/sync/status`：哆啦校圈同步状态
- `GET /admin/sync/xym/status`：校园喵同步状态
- `GET /admin/sync/status/all`：全部来源合并状态
- 校园喵 Feed：`GET /xrpc/app.bsky.feed.getFeed?feed=at://<did>/app.bsky.feed.generator/xym`

默认地址为 `http://localhost:3000`。

## 环境变量

| 变量 | 默认值 | 说明 |
| :--- | :--- | :--- |
| `OPEN_CAMPUS_HOST` | `0.0.0.0` | 监听地址 |
| `OPEN_CAMPUS_PORT` | `3000` | 监听端口 |
| `OPEN_CAMPUS_PUBLIC_URL` | `http://localhost:3000` | 对外地址 |
| `OPEN_CAMPUS_DOMAIN` | `campus.local` | Handle 域名后缀 |
| `OPEN_CAMPUS_DATA_DIR` | `data` | 数据目录 |
| `OPEN_CAMPUS_DB_PATH` | `<data>/open-campus.db` | SQLite 路径 |
| `OPEN_CAMPUS_BLOB_DIR` | `<data>/blobs` | Blob 目录 |
| `OPEN_CAMPUS_DLXY_SCHOOL_ID` | `12` | 默认哆啦校圈学校 |
| `OPEN_CAMPUS_XYM_SCHOOL_ID` | `3` | 默认校园喵学校 |

生产密钥与公共地址见 [`deploy/closed/server.env.example`](../deploy/closed/server.env.example)。
