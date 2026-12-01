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

`just e2e --with-dlxy --with-xym` 用临时数据目录联调后端、同步器和 Web。每个启用的上游来源完成同步后，脚本会生成该来源的事件简报，把简报中的原帖 URI 交给后端回查。双源联调需要回环 TCP 和到两个上游的 HTTPS 连接。

Cargo 1.91 及以上在组织工作区的 `target/cargo-build/` 复用中间产物，各仓的可执行文件仍放在各自的 `target/`。Web 类型检查会复用上次结果。`just setup` 会按需编译翻译，调试 Metro 缓存问题时用 `just web --clear`。

`just dev` 会自动停掉本项目遗留的旧实例；端口被其他程序占用时会直接报错。

## 调试接口

- `GET /health`：健康检查
- `GET /admin/sync/status`：哆啦校圈同步状态
- `GET /admin/sync/xym/status`：校园喵同步状态
- `GET /admin/sync/status/all`：全部来源合并状态
- 校园喵 Feed：`GET /xrpc/app.bsky.feed.getFeed?feed=at://<did>/app.bsky.feed.generator/xym`

默认地址为 `http://localhost:3000`。

## 校园订阅规则

启动时将 `OPEN_CAMPUS_FEEDS_FILE` 指向本地 TOML 文件。每条 `[[feeds]]` 规则会出现在 Feeds 搜索中，并以同一个 `key` 提供 XRPC 和 Atom 地址。

```toml
[[feeds]]
key = "ncut-lost-and-found"
display_name = "北方工业大学 · 失物招领"
description = "最近两天的失物招领"
school = { dlxy = 12, xym = 3 }
tag = "#失物招领"
hours = 48
sort = "newest"
```

可用 `source` 限定一个来源，取值为 `dlxy`、`xym` 或 `local`。`school` 按平台填写学校编号，`tag` 匹配完整标签，`hours` 按发帖时间筛选。省略对应字段即省略该筛选。`sort` 默认为 `newest`，也可设为 `oldest`。修改文件后重启服务，旧规则的游标需要从首屏重新获取。

- Atom 地址为 `/feeds/ncut-lost-and-found.xml`。
- XRPC 使用 `app.bsky.feed.getFeed`，其中 `feed` 为 `at://<服务 DID>/app.bsky.feed.generator/ncut-lost-and-found`。

## 站内社交

封闭模式首页的 Discover 使用 `discover` Feed。本校近期同步帖可补充站内原创，排序使用站内互动。推荐模式下，刷新和下滑使用同一个游标，依次加载本次浏览中尚未返回的帖子。站内原创可以继续翻到更早的历史。返回空页后，手动刷新可以从上一个游标继续检查新帖。浏览进度保存在服务进程中，游标在服务重启或闲置 30 分钟后失效。「全部动态」对应按时间排序的 `all`。

设置 `OPEN_CAMPUS_DISCOVER_MODE=shadow` 后，Discover 继续返回时间流，并通过服务端日志对比新旧首 10 条的近期原创数、24 小时内零互动原创数、作者数、返回条数和选帖耗时。日志统计的是服务端选帖。切换模式需要重启服务并重新加载首屏。

封闭模式下，客户端通过本地 XRPC 使用关注与列表、入门包、引用帖与回复权限、活动订阅、私信与群聊。群聊邀请与入门包分享链接使用当前 Web 站点。私有草稿同步至站内账号，尚未发布的媒体沿用客户端的设备本地引用。

账号邮箱确认、换绑、邮箱两步验证、密码重置和删除确认通过本地 sendmail 兼容程序投递。两个邮件环境变量均配置后才启用投递，依赖邮件的操作在邮件不可用时返回 503。应用密码撤销后，由该密码新签发的会话也会失效。升级前签发且没有凭据标识的访问令牌可以用到原定到期时间，刷新时需要重新登录。

账号设置的「导出我的数据」下载带签名的 AT Protocol CAR。备份包含公开仓库记录。恢复接口 `com.atproto.repo.importRepo` 验证原账号签名，只补齐同一 DID 的缺失记录，遇到冲突时整批回滚。媒体二进制、私信、草稿和通知属于独立数据。

Web、iOS 和 Android 通过站内视频服务上传和播放视频。API 调用本机 FFmpeg 和 ffprobe 转为 MP4，浏览器与原生播放器通过 HTTP Range 读取。缺少任一程序时，上传能力自动关闭。站内审核收件箱支持查看本人提交的举报、账号处置和申诉进度。

原生系统推送部署独立的 APNs/FCM 中继，详见 [封闭部署](../deploy/closed/README.md#原生推送)。公网联邦、跨主机迁移、短信通讯录匹配、第三方年龄验证和 Atmosphere 外部服务仍处于封闭站点的边界外。

原生客户端构建使用 `EXPO_PUBLIC_OPEN_CAMPUS_SERVICE` 作为站点入口。若入口是标准端口的 HTTPS，构建配置会为 iOS 和 Android 添加该域名的应用链接。部署时将签名对应的 `apple-app-site-association` 和 `assetlinks.json` 放在 Web 根目录的 `.well-known/` 下，再用安装后的应用验证链接跳转。

前端封闭模式在开发时可用 `EXPO_PUBLIC_OPEN_CAMPUS_CLOSED=false` 临时关闭，但 production/TestFlight 构建会强制开启并拒绝关闭请求。站内审核默认信任 `did:web:labeler.<domain>`，可用 `EXPO_PUBLIC_OPEN_CAMPUS_LABELER_DID` 覆盖；原生应用名称和 slug 可用 `OPEN_CAMPUS_APP_NAME`、`OPEN_CAMPUS_APP_SLUG` 覆盖。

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
| `OPEN_CAMPUS_DISCOVER_MODE` | `ranked` | `ranked` 为推荐，`shadow` 为时间流加旁路对照，`chronological` 为时间流 |
| `OPEN_CAMPUS_FEEDS_FILE` | 未设置 | 校园订阅规则 TOML 路径 |
| `OPEN_CAMPUS_SENDMAIL` | 未设置 | 本地 sendmail 兼容程序的绝对路径，调用参数为 `-i -t` |
| `OPEN_CAMPUS_MAIL_FROM` | 未设置 | 账号邮件的发件地址 |
| `OPEN_CAMPUS_FFMPEG` | `/usr/bin/ffmpeg` | 站内视频转码程序的绝对路径 |
| `OPEN_CAMPUS_FFPROBE` | `/usr/bin/ffprobe` | 站内视频检测程序的绝对路径 |
| `OPEN_CAMPUS_PUSH_WORKER_TOKEN` | 未设置 | 启用原生推送时供本机中继访问队列的独立凭据 |

生产密钥与公共地址见 [`deploy/closed/server.env.example`](../deploy/closed/server.env.example)。
