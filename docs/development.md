# 本地开发手册

## 1. 模块检查与定向测试

| 改动范围 | 快速检查 | 定向测试 |
| :--- | :--- | :--- |
| Rust 后端 (`server/`) | `just quick` | `just test-server login_gate` |
| Web 前端 (`social-app/`) | `just quick web` | `just test-web src/lib/media/__tests__/localAsset.test.ts` |
| 采集与同步 (`crates/*`) | `just quick campus-sync` | `cargo test -p campus-sync` |
| 推送中继 (`push-relay/`) | `just quick push-relay` | `cd push-relay && go test -race ./...` |
| 全栈隔离冒烟 / E2E | `just verify-deploy` | `just smoke-isolated` / `just e2e` |

## 2. 本地调试配方

- **端口与缓存**：`just dev` 默认占用 `:3000`（后端）和 `:8081`（Web），可用 `OPEN_CAMPUS_PORT`、`OPEN_CAMPUS_WEB_PORT` 覆盖；Metro 缓存位于 `.cache/metro/`，异常时用 `just web --clear`。
- **同步校园动态**：`just schools` 查看学校源 -> `just enable bupt-xym` 启用其他高校 -> `just sync --pages 1` 拉取帖子与图片到本地 Blob。
- **模拟生产登录墙 + 邀请制**：本地默认关闭两项开关；需联调注册准入时：
  ```bash
  just invite issue --count 1 --note "dev"
  OPEN_CAMPUS_REQUIRE_LOGIN=on OPEN_CAMPUS_INVITE_REQUIRED=on just dev
  ```
- **本地网页管理后台**：注册账号后执行 `just admin add <did>`，用**主密码**登录 `http://localhost:3000/admin/ui/login`。
- **Android 增量开发与出包**：`just android` 自动命中 `.expo/build-cache/` 按 ABI 缓存的 APK；只改 JS 时用 `just android-start`；改配置插件用 `just android-prebuild`；打未签名 Release 包用 `just android-apk`。
- **PWA 图标更新**：Web 已内置 `manifest.webmanifest`（需 HTTPS 或 `localhost` 触发安装），更换品牌图标后在 `social-app/` 执行 `./scripts/generate-pwa-icons.sh`。
- **自定义专题 Feed**：将 `OPEN_CAMPUS_FEEDS_FILE` 指向 TOML 文件（定义 `[[feeds]]` 的 `key`、`display_name`、`school`、`tag`、`hours`），重启后端即可在 Feeds 页搜索订阅。

## 3. 核心环境变量

| 变量 | 本地默认 | 生产推荐 | 说明 |
| :--- | :--- | :--- | :--- |
| `OPEN_CAMPUS_ENV` | 未设置 | `production` | 生产模式强制默认开启登录墙、邀请制与 `Secure` Cookie |
| `OPEN_CAMPUS_HOST` / `_PORT` | `0.0.0.0` / `3000` | 容器 `0.0.0.0` / 原生 `127.0.0.1` | 后端监听地址与端口 |
| `OPEN_CAMPUS_PUBLIC_URL` | `http://localhost:3000` | `https://campus.example.edu` | 公开地址（须与 Web 构建 `EXPO_PUBLIC_OPEN_CAMPUS_SERVICE` 一致） |
| `OPEN_CAMPUS_DOMAIN` | `campus.local` | `campus.example.edu` | 用户 Handle 域名后缀 |
| `OPEN_CAMPUS_DATA_DIR` | `data` | `/var/lib/open-campus` | 数据目录（下含 `open-campus.db` 与 `blobs/`） |
| `OPEN_CAMPUS_JWT_SECRET` | 开发内置值 | `openssl rand -hex 32` | 会话与 Blob Cookie 签名密钥 |
| `OPEN_CAMPUS_KEY_SECRET` | 同 `JWT_SECRET` | 独立 32 字节 hex | 托管账号密钥主密钥（迁移旧库须保持不变） |
| `OPEN_CAMPUS_ADMIN_TOKEN` | 未设置 | 独立 32 字节 hex | `/admin/*` HTTP 接口 Bearer Token |
| `OPEN_CAMPUS_ADMIN_ORIGIN` | 未设置 | `http://localhost:8443` | 允许 SSH 隧道访问 `/admin/ui/` 的本机回环 Origin |
| `OPEN_CAMPUS_REQUIRE_LOGIN` | `off` | `on` | 全站登录墙（匿名请求除登录/身份白名单外一律 `401`） |
| `OPEN_CAMPUS_INVITE_REQUIRED` | `off` | `on` | 注册与迁移创建本地账号要求有效邀请码 |
| `OPEN_CAMPUS_DISCOVER_MODE` | `ranked` | `ranked` | 发现页默认按推荐排序，`chronological` 按时间排序 |
| `OPEN_CAMPUS_POST_TAGS` | 未设置 | 未设置 | 服务端可读的 TOML 标签文件路径，示例见第 4 节 |
| `OPEN_CAMPUS_DISCOVER_INCLUDE_SYNCED` | 见第 4 节 | 同左 | 仅配置好 Gemini 和标签文件的推荐模式默认开启。显式 `off` 同时停止后台分类 |
| `OPEN_CAMPUS_TRUSTED_PROXIES` | `127.0.0.1/32,::1/128` | 容器含 `10.89.0.0/24` | 受信任反代网段（从右向左剥离 `X-Forwarded-For`） |
| `OPEN_CAMPUS_MAIL_FROM` | 未设置 | `no-reply@campus.example.edu` | 邮件发件人（配合 `OPEN_CAMPUS_RESEND_API_KEY` 或 `OPEN_CAMPUS_SENDMAIL`） |
| `OPEN_CAMPUS_RESEND_URL` | `https://api.resend.com/emails` | 容器 `http://open-campus-edge:8081/resend/emails` | Resend 发信地址（无外网 API 容器走 edge 内部中继） |
| `OPEN_CAMPUS_TRANSLATE_PROVIDER` / `_URL` | 未设置 | `gemini` + 容器 `http://open-campus-edge:8081/gemini/v1beta/models/gemini-3.5-flash-lite:generateContent` | 翻译服务类型与地址（支持 `gemini` 或通用 `relay`；URL 含 `:generateContent` 时自动识别为 `gemini`） |
| `OPEN_CAMPUS_TRANSLATE_TOKEN` | 未设置 | Gemini API Key（或 Relay Bearer Token） | 翻译服务凭据（Gemini 通过 `x-goog-api-key` 请求头传递） |
| `OPEN_CAMPUS_FFMPEG` / `_FFPROBE` | `/usr/bin/ffmpeg` / `ffprobe` | 同左 | 视频转码程序路径；缺失时自动禁用视频上传 |
| `OPEN_CAMPUS_PUSH_WORKER_TOKEN` | 未设置 | 32 字节随机密钥 | `push-relay` 拉取 `/internal/push/*` 的凭据 |

## 4. 发现页的镜像筛选

设置 `OPEN_CAMPUS_POST_TAGS` 指向以下格式的 TOML 文件。服务启动时读取文件，修改后需重启。每个标签需要名称和非空描述。`hide_in` 目前只支持 `discover`，省略或置空时仅记录标签。

```toml
[tags.ad_service]
description = "代课、代写、跑腿、代取等有偿服务的招揽或求购，仅讨论或吐槽这些现象的不算"
hide_in = ["discover"]

[tags.ad_trade]
description = "二手、闲置、门票的出售或求购，通常带价格或联系方式，正常讨论除外"
hide_in = ["discover"]
```

分类复用翻译的 Gemini 配置（`OPEN_CAMPUS_TRANSLATE_PROVIDER=gemini`、`OPEN_CAMPUS_TRANSLATE_TOKEN` 和可选的 `OPEN_CAMPUS_TRANSLATE_URL`）。**启用后会将镜像正文和标签定义发送到配置的 Gemini 服务，可能产生费用。** 未配置 Gemini、缺少密钥或标签文件无效时，即使设为 `on` 也仅展示站内内容。仅配置翻译不会启用分类。

- 推荐排序在 Gemini 和标签配置齐全时默认开启镜像，仅选择本校来源。时间排序默认关闭镜像，显式开启后沿用“全部动态”的来源范围，包括已启用并置顶的外校源、无学校编号的旧格式帖。
- 两种模式仅考虑最近 48 小时内有正文的 dlxy/xym 镜像主帖。后台逐帖分类，空闲时每 10 秒检查一次。只发送正文，不发送作者资料或图片。模型返回的标签必须在配置中，空数组表示没有命中。任一标签要求隐藏时，该帖不会在发现页出现。
- 发现页请求只读 SQLite 缓存。正文或标签定义变化会使旧分类失效，未完成或失败时暂不展示该镜像。失败后从领取任务起冷却 5 分钟再试；连续失败时后台任务从 10 秒起指数退避，最多 5 分钟，并在日志中记录失败原因。模型可能误判，不影响原动态源或站内原创。

推荐模式保留前 10 条中的 5 个原创优先位（候选充足时）。外站互动最多计 30 分，折算后的加分低于同一时间发布的站内原创的加分。发现页的筛选不会改动同步数据、全部动态、哆啦校圈或校园喵。可用 `cargo test -p open-campus-server --test discovery_and_ops discover` 验证。
