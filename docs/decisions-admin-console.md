# 网页管理后台决策记录

- 日期：2026-12-11
- 状态：已实现
- 范围：`open-campus`（不含 `open-campus-next`）

## 结论

1. **后台由 Rust server 直接渲染页面。** 在现有 axum 服务里加 `/admin/ui/*` 路由，用 askama 模板在服务器上生成 HTML，局部刷新用 htmx。htmx 文件随服务器一起提供，不走外部 CDN，符合封闭模式。不建独立的前端项目。
2. **管理员用自己的站内账号登录。** 管理员名单单独建一张 `admins` 表，存账号的 DID。表结构和管理方式照搬 `trusted_verifiers`：增删只能用 CLI 子命令 `open-campus-server admin add|remove|list`，每次变更在同一事务里写审计记录。网页上不提供增删管理员的入口。
3. **后台使用独立的会话 cookie。** 登录后签发 `oc_admin` cookie，属性为 `HttpOnly; Secure; SameSite=Strict; Path=/admin`，有效期较短。这个 cookie 和 Blob 用的 cookie（`SameSite=Lax`）分开。每次请求重新查 `admins` 表，账号被移出名单后立即失去权限，不必等 cookie 过期。
4. **只接受主密码登录。** 用 App Password 签发的会话不能进后台，被盗的 App Password 因此拿不到管理权限。
5. **写操作防 CSRF（跨站请求伪造）。** cookie 设为 `SameSite=Strict`，所有 POST 请求还要校验 `Origin` 或 `Referer`，必须是本站来源。
6. **审计记录到人。** 网页操作写入 `moderation_audit_log.actor` 的是操作者的 DID。通过 `admin_token` 调用接口时，actor 记为 `token`。
7. **保留 `admin_token` Bearer 接口。** 现有的 `/admin/*` JSON 接口继续给脚本使用。网页和脚本共用同一套业务函数，不各写一份逻辑。
8. **访问方式：仅服务器本机 + SSH 隧道。** 反向代理（`deploy/closed/nginx.conf`）对 `/admin` 与 `/admin/*` 统一返回 `404`，不向公网暴露后台；服务端对携带 `X-Forwarded-For`、`X-Real-IP` 或 `Forwarded` 任一转发头的 `/admin/ui/*` 请求直接返回 `404` 兜底。管理员通过 `ssh -L` 转发到本机监听端口访问，并通过 `OPEN_CAMPUS_ADMIN_ORIGIN` 显式配置允许的回环来源（仅允许 `localhost` / `127.0.0.1` / `::1`，非回环值启动即报错并被运行时拒绝）。

## 页面（≤10）

| 页面 | 依赖的现有能力 |
| --- | --- |
| 登录 / 登出 | `sessions.rs` 的密码校验 |
| 概览：同步状态 | `misc::all_sync_status` |
| 举报队列 + 详情处理 | `moderation::list_reports` / `take_action` |
| 申诉队列 | `moderation::list_appeals` |
| 审计日志 | `moderation::audit` |
| 分享统计 | `share::share_stats` |
| 发送系统通知 | `notification::send_system_notice` |
| 邀请码（管理员不限量签发、撤销） | `invite` 模块 |
| 管理员名单（只读） | 新增的 `admins` 表 |

## 为什么不选 React 或 Compose

- 页面不超过 10 个，只有几个管理员使用。单独维护一个 SPA（单页前端应用）的构建、部署、跨域和 CSP 配置，成本超过收益。
- Compose for Web 把整个界面画在 canvas 上，加载慢，浏览器自带的查找、复制、无障碍功能都用不了，而且仓库里目前没有 Kotlin。
- 如果以后后台需求明显变多（复杂看板、大量批量操作），再评估改用 React（Vite + Refine）。业务函数已经和页面分开，迁移时只需要重写页面层。

## 威胁模型

防的是：

- 公网扫描、撞库或误配反向代理将管理后台暴露到公网：主防线是 `open-campus-server` 仅监听本机回环、`deploy/closed/nginx.conf` 对 `/admin` 与 `/admin/*` 返回 404 以及 `deploy/closed/verify.sh` 的配置校验；服务端对带 `X-Forwarded-For` / `X-Real-IP` / `Forwarded` 头的 `/admin/ui/*` 返回 404 仅作为纵深兜底（前提是反代会附加转发头——nginx 默认不附加 XFF，必须依赖主防线而不是单靠转发头检查）。
- 普通用户或未登录访客访问后台。
- App Password 泄露后被用来提升到管理权限。
- 第三方网站通过 CSRF 诱导管理员执行写操作。
- 管理员被移出名单后继续使用旧会话。

不防：

- 管理员主密码被盗（或服务器 SSH 权限失守）。这种情况按[可信认证者运维](trusted-verifier.md)的事故流程处理：重置密码、撤销会话、移出名单，并轮换受影响 SSH 密钥。后台二次验证（TOTP）另行决策。

## 实现位置

- 数据迁移与名单管理：`server/src/db/admins.sql`（Migration v16）、`server/src/admin/mod.rs`、`server/src/main.rs`（`open-campus-server admin list|add|remove`）、`scripts/admin.sh`
- 会话 cookie 与 CSRF 校验：`server/src/auth.rs`（`SCOPE_ADMIN`、`oc_admin`、`ADMIN_SESSION_TTL_SECS`）、`server/src/security.rs`（`verify_same_origin`）、`server/src/admin/auth.rs`
- 页面与模板：`server/src/admin/ui.rs`、`server/templates/admin/`、`server/src/admin/assets/admin.css`
- 本地托管 htmx：`server/src/admin/assets/htmx.min.js`（版本 `2.0.4`，SHA256：`e209dda5c8235479f3166defc7750e1dbcd5a5c1808b7792fc2e6733768fb447`）
- 自动化测试：`server/tests/admin_roster.rs`、`server/tests/admin_auth.rs`、`server/tests/admin_ui.rs`
- 运维说明：[网页管理后台运维](admin-console.md)
