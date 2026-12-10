# 全站内容登录可见决策记录

- 日期：2026-12-07
- 状态：已实现（服务端、客户端、邀请制）；原生视频补丁待真机编译验证
- 范围：`open-campus`（不含 `open-campus-next`）
- 关系：本决策取代 [`decisions-login-gated-external.md`](./decisions-login-gated-external.md) 中「匿名仍可浏览站内原创内容」的部分；外部内容的来源标记与迁移申诉例外继续有效。

## 结论

1. **匿名请求不返回任何站内内容。** Feed、发现、热榜、搜索、话题、主页、帖子直链、列表、通知、私信、书签、投票、视频、Atom、分享解析全部要求登录。Support / Privacy / Terms / Community Guidelines / Copyright / 邀请落地页属于非内容页，可以匿名访问。
2. **服务端默认拒绝。** `/xrpc/*` 采用白名单放行，未列入白名单的路径在进入 handler 之前返回 `401 AuthenticationRequired`；不依赖各个 handler 自己记得鉴权。生产环境未显式设置开关时默认开启；本地与测试默认关闭。
3. **ATProto 公开读一并关闭。** `com.atproto.repo.getRecord`、`listRecords`、`describeRepo`、`com.atproto.sync.getRepo`、`getBlob` 不再匿名可读。本站不再作为公开 ATProto 节点服务第三方客户端或 relay。
4. **Blob 走会话鉴权。** Web 使用 HttpOnly cookie，原生客户端通过图片请求注入 `Authorization` 头；移除 `/blobs/` 的 `public, immutable` 缓存。
5. **注册改为邀请制。** 现有用户全部 grandfather；每人每自然月（UTC+8）2 个邀请码，不累积；单次使用、30 天过期、可撤销；管理员不限量。邀请码只做准入，不做连坐追责。
6. **客户端先判定会话，再渲染内容。** 无会话只渲染登录/注册/找回密码/邀请落地页；登出或 401 时清空本地内容缓存。
7. **搜索与预览不泄露内容。** `robots.txt` 全禁、全站 `X-Robots-Tag: noindex`、OG 只给通用卡片。分享图保留，但生成需要登录，且被视为用户主动导出。
8. **登录页按 X 的版式结构重做，但不展示任何帖子预览。** 只复刻结构、分区和交互，不复制品牌资产与文案。

## 威胁模型

防的是：

- 未登录访客通过 Web、App、深链、搜索引擎、社交预览获取内容。
- 未登录爬虫直接调用 `/xrpc/*`、`/blobs/*`、`/feeds/*`、`/plc/*`。
- 通过 `getRecord` / `listRecords` / `getRepo` / `getBlob` 绕过展示层。

不防：

- 已登录用户批量抓取。邀请制不做连坐追责，这是明确接受的成本。
- 用户把正文截图、分享图 PNG 或复制的链接带到站外。
- 已被搜索引擎、第三方镜像、聊天记录保存的历史副本。

## 匿名白名单

只放行功能性入口，不放行内容：

- 认证：`com.atproto.server.createAccount`、`createSession`、`refreshSession`、`deleteSession`、`requestPasswordReset`、`resetPassword`、`requestEmailConfirmation`、`confirmEmail`、`requestAccountDelete`
- 注册辅助：`com.atproto.temp.checkHandleAvailability`、`com.atproto.server.describeServer`
- 身份：`com.atproto.identity.resolveHandle`、`resolveDid`、`resolveIdentity`、`/.well-known/did.json`、`/.well-known/atproto-did`、`/plc/{did}`、`/plc/{did}/log`
- 邀请：邀请落地页校验接口（只返回码是否有效，不返回邀请人信息）
- 运维：`/health`
- 迁移申诉：`org.openncut.migration.*`（查号、申诉、解绑；不返回帖子正文）
- 内部：`/admin/*`、`/internal/push/*` 保持各自 token 校验，不受 viewer 登录墙拦截
- 静态：`/`、`/static/*`、`/assets/*`、`/icons/*`、`/manifest.webmanifest`、`/sw.js`、`/theme-init.js`、`/robots.txt`
- CORS 预检 `OPTIONS`

其余全部 401，包括 `/feeds/*`、`/blobs/*`（无有效 cookie）、`app.openncut.share.resolveCard`、全部内容 XRPC。

## 实现要点

### 服务端

- 在 `auth::validate_account_session` 之前增加一层 `require_login` 中间件，按方法 + 路径做默认拒绝。
- 放行判断只认路径白名单；白名单 handler 自己继续做 token/验证码校验。
- 匿名请求在访问数据库之前返回统一 `401 AuthRequired`，避免通过 404/401 差异枚举记录是否存在。
- `com.atproto.server.getSession`、`app.bsky.*`、`chat.bsky.*`、`tools.ozone.inbox.*`、`social.opencampus.*` 默认要求 access token。
- 保留 `admin`、`push worker`、`moderation inbox` 的独立鉴权；中间件只跳过，不放宽。
- 新增环境开关 `OPEN_CAMPUS_REQUIRE_LOGIN`，支持 `off` / `shadow` / `on` 三档：
  - `shadow`：放行但记录 `anonymous_allowed` 审计日志，用于上线前发现漏网路径。
  - `on`：真正 401。
- 内容类 API 统一 `Cache-Control: no-store`，避免登出后回退仍能看到。

### Blob

- 登录、刷新、注册成功时下发独立的 blob 会话 cookie：
  - 生产：`__Host-oc_blob`，`HttpOnly; Secure; SameSite=Lax; Path=/`
  - 开发跨源：`SameSite=None; Secure`，CORS 开 `allow_credentials`
  - cookie 绑定 `sid` 与 `session_version`，登出、改密、封禁后立即失效
- Web `<img src="/blobs/{cid}">` 自动带 cookie；原生图片组件注入 `Authorization`。
- `/blobs/*` 校验 cookie 或 access token，未通过返回 401；响应 `Cache-Control: private, no-store`。
- nginx 删除 `/blobs/` 的 `expires 1y` 和 `public, immutable`；禁止任何共享缓存。
- `com.atproto.sync.getBlob` 与 `/blobs/*` 共用鉴权，但前者只服务登录态 API 调用。

### 客户端

- 启动时先恢复会话并校验，再挂载内容路由；无会话只渲染 `LoggedOut`。
- 未登录访问任意深链 → 跳登录，记录 `returnTo`，登录后回原页；PWA `start_url` 同样处理。
- 断网/刷新 token 失败 → 视为未登录，不展示旧内容。
- 登出、401、账号停用：
  - 清 React Query 缓存与 persisted 账号数据
  - 清 MMKV / AsyncStorage 中的内容缓存
  - 清图片缓存与浏览器 Cache Storage
  - 调 `deleteSession` 撤销会话并清 blob cookie
- 多标签页通过 `BroadcastChannel` / `storage` 事件同步登出。
- 401 拦截器只对内容请求跳登录，不把登录页自身拖进循环。

### 分享与预览

- 分享图生成继续要求登录；PNG 内容视为用户主动导出，不再追加技术限制。
- `/s/{id}` 与 `resolveCard` 要求登录；扫码后先登录再跳原帖。
- 所有公开链接只返回通用 OG 卡片，不含作者、正文、封面。
- 搜索爬虫拿到 302 到登录或 401，不返回内容；已收录页面通过 Search Console / Bing 工具申请移除。
- Atom `/feeds/*` 直接下线，不保留匿名 RSS。

### 邀请制

- 新表与审计：
  - `invite_codes(id, code_hash, code_prefix, inviter_did, period, created_at, expires_at, used_at, used_by_did, revoked_at, revoked_by, revoke_reason, admin_issued, note)`
  - `invite_audit_log(id, action, invite_id, actor_type, actor_id, target_did, reason, created_at)`
  - `users.invited_by_did`（仅审计，不做连坐）
- 配额按 `inviter_did + period` 统计自然月已签发数量（仅普通用户自发码）；UTC+8 每月 1 日重置，不累积；每月固定 `2` 个，不做自定义个人配额。
- 码单次使用、30 天过期、可撤销；撤销不返还当月配额，且用户不可撤销已过期或管理员签发的码；账号注销自动撤销名下有效未使用邀请码。
- 严格准入：当 `OPEN_CAMPUS_INVITE_REQUIRED` 开启时，所有新活跃本地账号激活均要求有效邀请码——涵盖注册 `createAccount` 及站外迁移 `claim_upgrade` / `claim_separate`；仅 `claim_merge`（合并至已有已激活账号）与 `opt_out` 免除邀请码。
- 管理端统一通过服务端 CLI（`open-campus-server invites issue|list|revoke` / `scripts/invites.sh`）发码、列码与撤销，不暴露 HTTP 管理发码接口；官方管理员签发不受每户每月 2 个配额限制。
- 邀请落地页只显示「有效/无效/已使用/已过期/已撤销」，不显示邀请人 handle、头像或资料；已登录用户访问 `/invite/:code` 自动重定向离开。
- 上线时先关闭公开注册，再开邀请码；避免「开放注册 + 登录墙」的窗口。

## 明确例外与接受风险

- `org.openncut.migration.*` 匿名可用：站外原作者需要在不注册的情况下查号、申诉、下架。该链路不返回帖子正文。
- 分享图是用户主动导出通道：生成需登录，但图片一旦发出，站外可见。
- 已登录用户可批量抓取：不做邀请连坐，按账号自身治理。
- DID / PLC 身份文档保持公开：登录、身份解析和申诉需要。
- 已被外部抓取或缓存的内容无法追回。

## 验收矩阵

| 场景 | 匿名 | 登录 |
| --- | --- | --- |
| Feed / 发现 / 热榜 / 搜索 / 话题 | 401 | 200 |
| 帖子直链 / 引用 / 回复 | 401 | 200 |
| 主页 / 关注 / 粉丝 / 列表 | 401 | 200 |
| 通知 / 私信 / 书签 / 投票 | 401 | 200 |
| `getRecord` / `listRecords` / `describeRepo` | 401 | 200 |
| `sync.getRepo` / `sync.getBlob` | 401 | 200 |
| `/blobs/{cid}` 无 cookie | 401 | 200 |
| `/blobs/{cid}` 过期/撤销会话 | 401 | — |
| Atom `/feeds/*` | 401/404 | — |
| `resolveCard` / `/s/{id}` | 401 | 200 |
| 登录 / 注册 / 找回 / 验证邮箱 | 200 | 200 |
| `describeServer` / `resolveHandle` / DID / PLC | 200 | 200 |
| 迁移申诉 | 200 | 200 |
| `/health` / 静态资源 | 200 | 200 |
| 管理端 token | 200（无 viewer） | 200 |
| 缓存 | 内容 API 与 blobs 均为 `no-store` | 同左 |

自动化测试：

- `server/tests/login_gate.rs`：`off` / `shadow` / `on` 三档、内容路由 401、白名单、前缀陷阱、登录态放行。
- `server/tests/blob_auth.rs`：无凭证、有效 Cookie/Bearer、过期、登出撤销、改密、停用、App Password 撤销、缓存头。
- `server/tests/invite.rs`：有效码、无效码、重复使用、过期、撤销、第 3 个码被拒、管理员不受限、旧用户登录不受影响。
- `server/tests/video_gate.rs`：视频 service token 只放行对应端点。
- 客户端：`auth-gate` / `LoggedOut` / `SplashScreen` / `AuthenticatedImage` / `InviteLanding` / 分享追踪的单元测试；`just test-web` 全量通过。
- 发布前建议：用 `OPEN_CAMPUS_REQUIRE_LOGIN=shadow` 跑一遍全站爬虫，审计日志中不应出现内容路径。

## 分阶段

1. **审计**：加 `OPEN_CAMPUS_REQUIRE_LOGIN=shadow`，跑全站路由与客户端，收集匿名放行日志。
2. **服务端硬切**：默认拒绝 + ATProto 读关闭 + blob cookie + `no-store`；nginx 去掉公共缓存。
3. **客户端登录墙**：登录页重做、会话门禁、登出清理、深链回跳。
4. **邀请制**：建表、兑换、配额、管理端、落地页；注册从关闭切到邀请码。
5. **收尾**：robots/noindex、OG 通用化、Atom 下线、已收录页面清理、监控 401 与登录转化。

## 实现位置

- **服务端**：
  - 开关与配置：`server/src/config.rs`（`OPEN_CAMPUS_REQUIRE_LOGIN`、`OPEN_CAMPUS_INVITE_REQUIRED`）
  - 默认拒绝门禁与白名单：`server/src/auth.rs`、`server/src/security.rs`、`server/src/xrpc/mod.rs`、`server/src/xrpc/routes/mod.rs`、`server/src/xrpc/routes/admin.rs`
  - 会话、Blob Cookie 与视频鉴权：`server/src/auth.rs`、`server/src/xrpc/server.rs`、`server/src/xrpc/server/sessions.rs`、`server/src/xrpc/misc.rs`、`server/src/xrpc/video/mod.rs`
  - 邀请制表结构与接口：`server/src/db/invite_codes.sql`、`server/src/db/schema.sql`、`server/src/db/migrations.rs`、`server/src/xrpc/invite.rs`
  - 自动化测试：`server/tests/login_gate.rs`、`server/tests/blob_auth.rs`、`server/tests/video_gate.rs`、`server/tests/invite.rs`
- **客户端（`social-app/`）**：
  - 会话门禁、深链回跳与登出清理：`src/lib/routes/auth-gate.ts`、`src/Navigation.tsx`、`src/Splash.tsx`、`src/state/session/index.tsx`、`src/state/session/network.ts`、`src/state/session/session-core.ts`、`src/state/shell/logged-out.tsx`、`src/view/com/auth/LoggedOut.tsx`
  - 匿名登录页与静态防索引壳：`src/view/com/auth/SplashScreen.web.tsx`、`public/index.html`、`public/robots.txt`
  - 图片与原生视频鉴权：`src/components/images/AuthenticatedImage.tsx`、`src/lib/media/blobAuth.ts`、`src/lib/media/manip.ts`、`src/components/Post/Embed/VideoEmbed/VideoEmbedInner/VideoEmbedInnerNative.tsx`、`patches/@bsky.app__video@0.4.2.patch`
  - 邀请制与分享追踪：`src/lib/api/invite.ts`、`src/screens/InviteLanding.tsx`、`src/screens/InviteCodes.tsx`、`src/screens/Signup/index.tsx`、`src/screens/Signup/state.ts`、`src/state/shell/pending-invite.ts`、`src/lib/api/share-card.ts`、`src/features/shareCard/useShareAttribution.ts`
- **部署与文档**：
  - `deploy/closed/server.env.example`、`deploy/closed/nginx.conf`、`deploy/closed/README.md`、`docs/development.md`

## 仍需真机验证

- Android / iOS 真机编译验证 `@bsky.app/video` 请求头补丁（`patches/@bsky.app__video@0.4.2.patch`），确认内嵌播放器与全屏播放均携带 `Authorization` 头且播放正常。
- 执行多语言目录提取与翻译更新（刷新新增中文/英文文案的 Lingui catalog）。
