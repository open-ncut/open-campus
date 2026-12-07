# 外部聚合内容登录可见决策记录

- 日期：2026-12-07
- 状态：已被 [`decisions-login-required-sitewide.md`](./decisions-login-required-sitewide.md) 取代（匿名可见面）；外部内容来源标记与迁移申诉例外仍有效
- 范围：`open-campus` 匿名可读面

## 结论

外部聚合内容（`dlxy` / `xym` 同步帖及其搬运号）仅对已登录用户展示。匿名用户仍可浏览站内原创内容、公开分享本地帖子，但不能通过 Feed、搜索、话题、主页或直链读取外部聚合内容。

## 理由

- 两家外部平台目前未授权搬运，匿名公开可读会把转载内容再公开分发一次。
- 邀请制阶段公开 SEO 不是增长主路径，登录门槛对真实新增影响有限。
- 有账号和邀请树才能做审核、封禁与溯源。

## 实现边界

- 服务端统一过滤：匿名请求只返回 `posts.source = 'local'` 的行；覆盖 Feed、发现、热榜、搜索、话题、Author Feed、列表 Feed、Feed Skeleton 与 Atom。
- 外部帖直链返回 `401 Login required to view external content`；本地帖回复、引用中的外部父帖/引用对象对匿名显示 `notFound`。
- 外部搬运号的 `getProfile` / `getProfiles` / `searchActors` / `getSuggestions` 对匿名隐藏。
- 匿名请求不再列出外部专属 Feed；混合 Feed 仍保留，只是内容只剩本地帖。
- 客户端在外部帖直链收到 401 时显示登录引导，而不是通用重试错误。

## 明确例外

- `org.openncut.migration.*` 的查号与申诉链路保留匿名可用：外部原帖作者需要在不注册的情况下找到并下架自己的内容。
- `com.atproto.repo.getRecord` / `listRecords` / `getBlob` 仍按 ATProto 公开语义可读。本决策是展示层过滤，**不是内容保密边界**；真正私密需要同时收紧 PDS 读路径，并与 ATProto 兼容性另做决策。
- 登录用户不受影响，仍可看到全部外部聚合内容。

## 验收

- `server/tests/visibility.rs` 覆盖匿名与登录两种视角的 Feed、搜索、直链、主页、Author Feed 与账号搜索。
