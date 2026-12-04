# 原生投票功能实施方案

- 状态：已确认；Phase 1–5 已实现，待人工验收
- 决策依据：[`docs/decisions-polls.md`](./decisions-polls.md)
- 目标：对标 X/Twitter 的轻量投票，跑通「创建 → 投票 → 截止/提前结束 → 展示结果」主链路
- 范围：`open-campus/server`（Rust + SQLite）与 `open-campus/social-app`（Expo/RN）

## 1. 目标与不做

### 做

- 2–4 个选项、单选、一人一票
- 时长：1 小时到 7 天，按天/小时/分钟设置
- 投票前隐藏票数和百分比；投票后或截止后可见
- 投票者匿名（对外不公开名单），不可改票、不可撤票
- 作者可以提前结束
- 投票只能配文字，不能和图片、视频、GIF、引用帖、链接卡片共存
- 主帖、回复、线程中的单帖都可以带投票
- 引用卡片只读展示，原帖才能投票
- 删除帖子级联删除票数
- 草稿不保存投票，保存时提示

### 不做

- 多选、投票者名单、视频选项（图片选项已另行实现，见 [`polls-option-images.md`](./polls-option-images.md)）
- 结果导出 CSV
- 按院系/身份筛选
- 结束通知、逐票通知
- 投票选项进入全文搜索或自动标签器
- 公开联邦场景下的投票互操作

## 2. 方案总览

```text
Composer 投票草稿
  └─ resolveEmbed()
       └─ post.record.embed = social.opencampus.embed.poll
            └─ createRecord / applyWrites
                 └─ save_post()
                      ├─ 校验选项/时长/组合/配额
                      ├─ 写 posts + post_records
                      └─ 写 polls（closes_at / ended_at）

Feed / getPost / getPostThread / getPosts
  └─ post_view()
       └─ embed_view()
            └─ poll::view()
                 ├─ polls（截止状态）
                 ├─ poll_votes（聚合计数、当前用户选择）
                 └─ 按 viewer 决定是否返回票数

投票 / 提前结束
  └─ social.opencampus.feed.votePoll / endPoll
       ├─ 校验登录、帖子可见、未截止、选项范围
       ├─ 写 poll_votes / polls.ended_at
       └─ 返回 poll#view
            └─ 前端 updatePostShadow({poll})
```

关键原则：

1. **投票定义在仓库记录里，票数只在服务端。** 帖子导出/迁移保留投票定义，但不保留选票。
2. **结果可见性由服务端计算。** 未投票且未截止时，响应里不出现票数，客户端无法绕过。
3. **投票一旦发布不可修改。** `putRecord` / `applyWrites#update` 必须拒绝改投票；不能只靠前端隐藏入口。
4. **投票是单帖的 `embed`。** 不引入线程级状态；每条帖子最多一个投票。

## 3. 协议与数据模型

### 3.1 投票记录

新增 lexicon：`social.opencampus.embed.poll`

```json
{
  "$type": "social.opencampus.embed.poll",
  "options": [
    { "text": "一食堂" },
    { "text": "二食堂" }
  ],
  "closesAt": "2026-12-04T12:00:00.000Z"
}
```

约束：

- `options`：2–4 项，每项 `text` 去首尾空白后 1–25 个字素，不能重复
- `closesAt`：RFC3339；相对帖子 `createdAt` 在 1 小时到 7 天之间
- 用户创建时 `closesAt` 必须大于当前时间；仓库导入允许历史时间
- 帖子 `text` 是投票问题，必须非空
- `embed` 必须直接是 `social.opencampus.embed.poll`，不能嵌套在 `recordWithMedia` 里
- 同一个帖子不能同时带媒体、引用、链接卡片

### 3.2 投票视图

新增 `social.opencampus.embed.poll#view`：

```json
{
  "$type": "social.opencampus.embed.poll#view",
  "options": [
    { "text": "一食堂", "votes": 12 },
    { "text": "二食堂", "votes": 8 }
  ],
  "totalVotes": 20,
  "closesAt": "2026-12-04T12:00:00.000Z",
  "isClosed": false,
  "showResults": true,
  "viewerVote": 0
}
```

未投票且未截止时：

```json
{
  "$type": "social.opencampus.embed.poll#view",
  "options": [
    { "text": "一食堂" },
    { "text": "二食堂" }
  ],
  "closesAt": "2026-12-04T12:00:00.000Z",
  "isClosed": false,
  "showResults": false
}
```

规则：

- `showResults = isClosed || viewerVote != null`
- `showResults=false` 时，响应中不出现 `votes`、`totalVotes`、`viewerVote`
- `isClosed = endedAt != null || now >= closesAt`
- 百分比由前端计算；后端只给原始计数，避免多端舍入不一致

### 3.3 自定义 XRPC

新增两个 procedure lexicon：

`social.opencampus.feed.votePoll`

```json
{
  "post": "at://did:.../app.bsky.feed.post/...",
  "option": 0
}
```

`social.opencampus.feed.endPoll`

```json
{
  "post": "at://did:.../app.bsky.feed.post/..."
}
```

两者都返回：

```json
{
  "poll": { "$type": "social.opencampus.embed.poll#view", "...": "..." }
}
```

错误码建议：

| 错误码 | HTTP | 场景 |
| --- | --- | --- |
| `PollInvalid` | 400 | 选项数量、长度、重复、时长非法 |
| `PollImmutable` | 400 | `putRecord` / `applyWrites#update` 试图改投票 |
| `PollNotFound` | 404 | 帖子不存在、不是本地投票、没有 poll 行 |
| `PollClosed` | 400 | 截止后或作者已结束 |
| `PollAlreadyVoted` | 409 | 已经投过，且不是同一个选项 |
| `PollOptionInvalid` | 400 | 选项下标越界 |
| `PollNotAuthor` | 403 | 非作者调用 `endPoll` |
| `PollLimitReached` | 429 | 同时进行中或当日创建超限 |

### 3.4 SQLite

新增迁移 `server/src/db/polls.sql`，版本号 11：

```sql
CREATE TABLE polls (
    uri TEXT PRIMARY KEY REFERENCES posts(uri) ON DELETE CASCADE,
    closes_at TEXT NOT NULL,
    ended_at TEXT,
    created_at TEXT NOT NULL
);

CREATE INDEX idx_polls_closes ON polls(closes_at);
CREATE INDEX idx_polls_created ON polls(created_at);

CREATE TABLE poll_votes (
    poll_uri TEXT NOT NULL REFERENCES polls(uri) ON DELETE CASCADE,
    voter_did TEXT NOT NULL REFERENCES users(did) ON DELETE CASCADE,
    option_index INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    PRIMARY KEY (poll_uri, voter_did)
);

CREATE INDEX idx_poll_votes_counts ON poll_votes(poll_uri, option_index);
```

说明：

- `polls` 是索引/状态表，投票定义仍以 `post_records.record_json` 为准
- `poll_votes` 的外键挂在 `polls` 上，删帖 → 删 `polls` → 删票
- `option_index` 从 0 开始
- `polls.created_at` 用于每日配额；`posts.created_at` 仍保留原值
- 迁移需要在 `server/src/db/migrations.rs` 注册为 version 11

### 3.5 状态机

```text
open ──(now >= closesAt)──> closed
  │
  └──(作者 endPoll)──────> closed
```

- 没有「重新打开」
- `ended_at` 只由作者提前结束写入
- 截止后 `votePoll` 返回 `PollClosed`
- 作者提前结束后，`closesAt` 仍保留原值；视图用 `endedAt`/`isClosed` 判断

## 4. 后端实现

### 4.1 写入校验

新增 `server/src/xrpc/poll.rs`，提供：

- `PollMeta { closes_at, options }`
- `validate_record(record: &Value, created_at: &str, mode: WriteMode) -> Result<Option<PollMeta>>`
- `insert_poll(conn, uri, meta, created_at)`
- `view(conn, post, viewer, embed) -> Result<Option<Value>>`
- `vote` / `end` handlers
- `write_routes()`

在 `server/src/xrpc/repo.rs` 中：

- 给 `PostWrite` 增加写入模式：`Create` / `Update` / `Import`
- `save_post()` 在写库前调用 `poll::validate_record`
  - `Update`：如果帖子已有 poll 行，或新记录带 poll，返回 `PollImmutable`
  - `Create`：校验结构、时长、选项、组合，并检查配额
  - `Import`：允许历史 `closesAt`，不检查配额；结构仍校验，非法 poll 跳过索引但保留记录
- 校验通过后，在同一个事务中写 `polls`
- 删除帖子沿用现有 `delete_post`，由外键级联清理
- `applyWrites#update` 走同一路径，因此自动被拦截
- `perform_create_record` 增加 `WriteMode` 参数：
  - `createRecord` / `applyWrites#create` 传 `Create`
  - `importRepo` 传 `Import`

额外校验：

- 投票帖的 `text.trim()` 不能为空
- `embed.$type` 必须直接等于 `social.opencampus.embed.poll`
- 不允许 `recordWithMedia` 里嵌套投票
- 不允许多个投票（结构上只有一个 `embed`）

### 4.2 视图组装

在 `server/src/xrpc/post_features.rs::embed_view()` 里，判断到投票类型时直接调用 `poll::view()`：

```text
if embed.$type == "social.opencampus.embed.poll" {
    return poll::view(conn, post, viewer, embed);
}
```

`poll::view()`：

1. 查 `polls` 行；没有就返回 `None`（外部同步帖或非法记录不渲染）
2. 查当前用户投票：
   ```sql
   SELECT option_index FROM poll_votes
   WHERE poll_uri = ?1 AND voter_did = ?2
   ```
3. 查聚合计数：
   ```sql
   SELECT option_index, count(*) FROM poll_votes
   WHERE poll_uri = ?1 GROUP BY option_index
   ```
4. 计算 `isClosed`、`showResults`
5. `showResults=false` 时省略 `votes` / `totalVotes` / `viewerVote`
6. 返回 `social.opencampus.embed.poll#view`

性能：当前 `post_view` 本来就是逐帖查询（互动、标签、引用计数），v1 先沿用逐帖查询；如果信息流里投票帖多导致明显变慢，再改成按 URI 批量聚合。

### 4.3 投票与提前结束

`votePoll`：

- `require_viewer_did` 获取当前用户
- 解析 `post`，查 `get_post_by_uri`
- 检查帖子可见性（`blocked_post`）和审核下架（`ensure_post_not_removed`）
- 查 `polls` 行；没有返回 `PollNotFound`
- `isClosed` 返回 `PollClosed`
- 校验 `option` 在 `0..option_count`
- 插入：
  ```sql
  INSERT INTO poll_votes(poll_uri, voter_did, option_index, created_at)
  VALUES (?1, ?2, ?3, ?4)
  ON CONFLICT(poll_uri, voter_did) DO NOTHING
  ```
- 如果插入 0 行：
  - 同一选项：幂等返回当前视图
  - 不同选项：`PollAlreadyVoted`
- 返回 `poll::view`

`endPoll`：

- 查帖子、`polls` 行
- 只有 `post.author_did == viewer_did` 才能结束
- `UPDATE polls SET ended_at = ?now WHERE uri = ?1 AND ended_at IS NULL`
- 已结束则幂等返回当前视图
- 返回 `poll::view`

路由注册：

- 加到 `server/src/xrpc/routes/admin.rs::write_routes` 或单独的 `poll::write_routes`
- 走 `limit_write` 中间件，获得通用写入限流

### 4.4 配额

在 `save_post` 的 `Create` 模式下查询：

```sql
-- 同时进行中
SELECT count(*) FROM polls p
JOIN posts po ON po.uri = p.uri
WHERE po.author_did = ?1
  AND p.ended_at IS NULL
  AND p.closes_at > ?now

-- 当日创建
SELECT count(*) FROM polls p
JOIN posts po ON po.uri = p.uri
WHERE po.author_did = ?1
  AND p.created_at >= ?start_of_utc_day
```

- 同时进行中 ≤ 3
- 每日创建 ≤ 5
- 超限返回 `PollLimitReached`
- `Import` 模式跳过
- 写入在单个 SQLite 事务里，依赖单写者避免竞态

### 4.5 删除、导入、迁移

- **删除帖子**：现有 `delete_post` 删除 `posts`，外键级联 `polls` → `poll_votes`
- **删除账号**：`users` 删除级联 `poll_votes`；帖子删除级联 `polls`
- **导入仓库**：复用 `perform_create_record`，传 `Import`
  - 允许历史 `closesAt`
  - 创建 `polls` 行，票数从 0 开始
  - 非法 poll 不阻断整个导入；保留记录，跳过 poll 索引
- **迁移**：新增 version 11；旧库启动时自动建表，无需回填
- **导出**：`post_records` 已包含投票定义；`poll_votes` 不在仓库导出范围内

### 4.6 编辑边界

- 帖子一旦有投票，`putRecord` / `applyWrites#update` 一律拒绝
- 没有投票的旧帖也不能通过 update 添加投票
- 这样避免「问题/选项被改但 CID 已变」导致引用和历史不一致
- 前端本来不提供帖子编辑入口；服务端仍要防御

## 5. 前端实现

### 5.1 类型与解析

新增 lexicon：

- `social-app/lexicons/social/opencampus/embed/poll.json`
- `social-app/lexicons/social/opencampus/feed/votePoll.json`
- `social-app/lexicons/social/opencampus/feed/endPoll.json`

执行：

```bash
cd social-app
pnpm lexicons:generate
```

修改 `social-app/src/types/bsky/post.ts`：

- `Embed` 增加：
  ```ts
  | { type: 'poll'; view: $Typed<social.opencampus.embed.poll.View> }
  ```
- `parseEmbed()` 增加：
  ```ts
  if (isType(social.opencampus.embed.poll.view, embed)) {
    return { type: 'poll', view: embed }
  }
  ```
- `parseEmbed` 入参类型需要放宽，接受自定义 poll view

修改 `social-app/src/components/Post/Embed/index.tsx`：

- `Embed` switch 增加 `case 'poll'`
- 渲染新的 `PollEmbed`
- 投票内容按 `contentView` 做 `ContentHider`，和帖子正文的审核语义一致

### 5.2 展示组件

新增 `social-app/src/components/Post/Embed/PollEmbed.tsx`。

Props：

- `embed: EmbedType<'poll'>`
- `post?: PostView`
- `isWithinQuote?: boolean`
- `onOpen?: () => void`

状态：

- `isClosed`、`showResults` 以服务端返回为准
- 未投票且未截止：显示选项按钮 + 「投票后查看结果」+ 剩余时间
- 投票后：显示百分比条、总票数、自己的选项
- 截止后：所有人显示结果
- 引用卡片：`isWithinQuote=true` 时只读，点击跳原帖

交互：

- 点击选项 = 直接投票（推特式），不额外确认
- 投票中禁用全部选项并显示 loading
- 失败显示 toast，不改变本地结果
- 作者且未截止：底部显示「结束投票」，二次确认
- 截止时间到达：客户端定时器触发一次刷新，用 `getPosts` 重新取该帖并更新缓存

百分比：

- 前端按 `votes / totalVotes` 计算
- 展示最多 1 位小数（与 X 一致），不强制合计 100%；总数 0 时全部 0%
- 结果条按原始占比裁切，避免视觉比例被整数舍入放大

可访问性：

- 选项用 `accessibilityRole="button"` / radio 语义
- 进度条带 `accessibilityValue`
- 不依赖颜色区分自己的选项，使用勾选图标 + 文本

### 5.3 交互与缓存

新增 `social-app/src/state/queries/polls.ts`：

- `useVotePollMutation()`：调用 `social.opencampus.feed.votePoll`
- `useEndPollMutation()`：调用 `social.opencampus.feed.endPoll`
- 成功后将返回的 `poll` 写入 `updatePostShadow`

扩展 `social-app/src/state/cache/post-shadow.ts`：

- `PostShadow` 增加 `poll?: PollView`
- `mergeShadow()` 在存在 `poll` 时替换 `post.embed`
- `findPostsInCache()` 增加直接 post 查询（`['post', uri]`），确保详情页也能同步

这样一次投票会同时更新信息流、帖子详情、通知、搜索和引用卡片里同一个帖子的所有实例。

### 5.4 Composer

修改 `social-app/src/view/com/composer/state/composer.ts`：

```ts
export type PollDraft = {
  options: string[]          // 2–4
  duration: 3600 | 86400 | 259200 | 604800
}

export type EmbedDraft = {
  quote: Link | undefined
  media: ... | undefined
  link: Link | undefined
  poll: PollDraft | undefined
}
```

新增 action：

- `embed_update_poll { poll }`
- `embed_remove_poll`

约束：

- 添加 poll 时清空 `quote` / `media` / `link`
- 有 poll 时忽略媒体、引用、链接的添加（UI 同时禁用冲突按钮，避免静默丢失）
- 一条帖子最多一个 poll

新增 UI：

- `social-app/src/view/com/composer/poll/PollButton.tsx`
- `social-app/src/view/com/composer/poll/PollEditor.tsx`

编辑器：

- 2–4 个输入框
- 每项实时显示剩余字数（25 字素）
- 少于 2 项不能保存
- 选项为空/重复时内联报错
- 时长：天/小时/分钟三个下拉，范围 1 小时–7 天

修改 `Composer.tsx`：

- 工具栏增加投票按钮
- 有媒体/引用/链接时禁用投票按钮
- 有投票时禁用媒体/相机/GIF/引用按钮，显示提示
- `ComposerEmbeds` 增加投票预览
- `isEmptyPost()` 把 poll 也算作内容
- `canPost` 增加：有 poll 时问题文本必须非空、选项必须合法
- 发布指标增加 `hasPoll`
- 草稿保存时如果有 poll，提示「投票不会随草稿保存」，然后按现有逻辑保存（不序列化 poll）
- 线程中由 `activePost` 决定当前编辑的是哪条帖子的投票

修改 `social-app/src/lib/api/index.ts::resolveEmbed()`：

- 最优先处理 `draft.embed.poll`
- 生成：
  ```ts
  {
    $type: 'social.opencampus.embed.poll',
    options: poll.options.map(text => ({ text })),
    closesAt: toDatetimeString(
      new Date(Date.now() + poll.duration * 1000),
    ),
  } as app.bsky.feed.post.Main['embed']
  ```
- 不生成链接卡片、媒体、引用

草稿兼容：

- `serializeDraft` / `draftToComposerPosts` 不处理 poll
- 保存草稿时丢弃 poll；加载后 `poll: undefined`

### 5.5 文案与可访问性

新增文案（中英）：

- 「添加投票」
- 「投票选项」
- 「添加选项」
- 「移除选项」
- 「投票时长」
- 「1 小时–7 天」
- 「投票后查看结果」
- 「已结束 · {n} 票」
- 「结束投票」
- 「投票不会随草稿保存」
- 「投票不能与图片、视频或引用同时使用」

注意：

- 用「不公开投票者」而不是「完全匿名」，因为服务端仍保存 DID 用于去重
- 选项文本不解析 facets/链接，按纯文本渲染
- 移动端和 Web 共用 RN 组件，避免 DOM-only 实现

## 6. 测试计划

### 6.1 服务端

新增 `server/tests/polls.rs`，覆盖：

1. 创建 2–4 选项投票，时间线返回 `poll#view`
2. 未投票且未截止：不返回票数和百分比
3. 投票后：返回计数、`viewerVote`、`showResults=true`
4. 同一用户重复投票：不同选项返回 `PollAlreadyVoted`，同选项幂等
5. 另一用户投票前看不到计数，投票后能看到
6. 截止后所有人看到结果，投票返回 `PollClosed`
7. 作者提前结束；非作者返回 `PollNotAuthor`
8. 删除帖子后 `poll_votes` 级联清空
9. `putRecord` 修改投票返回 `PollImmutable`
10. 非法选项数量、长度、重复、时长返回 `PollInvalid`
11. 配额：第 4 个进行中投票、当日第 6 个投票被拒绝
12. 被拉黑/被下架的帖子不能投票
13. 引用视图包含 poll embed
14. 导入仓库中的历史投票成功，票数从 0 开始

补充：

- 现有 `end_to_end_xrpc_mvp_flow` 增加投票片段
- 迁移测试确认 `user_version == 11`
- 视图单元测试可用内存 SQLite 直接构造 `posts` / `polls` / `poll_votes`

### 6.2 前端

- `composer.test.ts`：
  - 添加投票清空媒体/引用/链接
  - 添加媒体清空投票
  - 选项数量、长度、重复校验
  - 草稿序列化不包含投票
- `PollEmbed.test.tsx`：
  - 未投票不显示计数
  - 投票后显示百分比和自己选项
  - 截止后显示结果
  - 引用模式只读
  - 作者看到「结束投票」
- `types/bsky/post` 解析测试：poll view 能识别，未知类型仍降级
- `post-shadow` 测试：poll 更新能合并到信息流和详情缓存
- `lib/api` 测试：poll draft 生成正确 `closesAt` 和 record
- 举报预览测试：poll 选项出现在报告预览里

### 6.3 端到端

- `just smoke-isolated` 增加投票 XRPC 流程
- `just e2e` 可选增加：发投票 → 信息流投票 → 结果显示 → 截止/结束
- 移动端手动验证：投票编辑器键盘、滚动、选项点击、结果条

## 7. 分阶段实施

### Phase 1：协议与存储

- 新增 lexicons
- 新增 `polls.sql` + migration v11
- `poll.rs`：记录校验、poll 行写入、视图组装
- `save_post` 接入创建/更新/导入三种模式
- 只读视图测试

交付：时间线能返回 poll view；未投票不泄露票数。

### Phase 2：投票与生命周期

- `votePoll` / `endPoll` 接口
- 配额、错误码、可见性/下架检查
- 删除级联、导入语义
- 服务端测试

交付：XRPC 层完整可用；`just test-server` 通过。

### Phase 3：前端只读展示

- 生成 lexicons
- `parseEmbed` + `PollEmbed`
- 信息流/详情/通知/引用卡片展示
- 举报预览
- 组件测试

交付：所有帖子渲染位置能正确显示投票（只读）。

### Phase 4：Composer

- `PollDraft`、reducer、编辑器、工具栏
- 发布时生成记录
- 组合限制
- 草稿提示
- 线程/回复支持
- 测试

交付：可以在 Web/Android 创建投票。

### Phase 5：交互与打磨

- 投票/结束 mutation
- `PostShadow` 缓存同步
- 截止定时刷新
- 作者提前结束
- 文案、可访问性、移动端细节
- E2E 和性能检查

交付：完整主链路，准备发布。

## 8. 风险与后续

| 风险 | 影响 | 处理 |
| --- | --- | --- |
| 导出/迁移丢票数 | 换实例后结果归零 | 已在 D4 接受；文档写明 |
| 小号刷票 | 结果可信度下降 | 账号限额 + 举报；后续可接校园身份 |
| 自定义 embed 别家客户端不认 | 外部客户端只看到文字 | 封闭模式接受；不承诺联邦互操作 |
| 信息流逐帖查票数 | 大量投票帖时变慢 | 先测量；必要时批量聚合 |
| 选项绕过自动标签 | 攻击性选项漏检 | 举报预览可见；后续评估标签器输入 |
| 草稿丢投票 | 用户重新填写 | 已提示；后续可扩展本地草稿字段 |
| 历史投票导入 | 截止状态/票数语义 | Phase 2 测试固定行为 |
| 时钟偏差 | 时长校验误判 | 允许少量偏差；客户端按服务端时间校准可后续做 |

后续可做：

- 图片选项已完成：见 [`polls-option-images.md`](./polls-option-images.md)
- 多选、投票者名单（需改存储和 D7）
- 结束通知（需后台任务）
- 结果导出 CSV
- 投票选项进入搜索/标签器
- Atom/OG 卡片的投票展示
- 按院系/身份筛选

## 9. 验收清单

- [ ] 2–4 个选项，25 字素上限，1 小时–7 天
- [ ] 投票前看不到票数和百分比
- [ ] 投票后看到结果，自己的选项有标记
- [ ] 截止后所有人看到结果，不能再投
- [ ] 作者可以提前结束，非作者不能
- [ ] 一人一票，不可改票/撤票
- [ ] 投票不能和媒体、引用、链接卡片共存
- [ ] 主帖、回复、线程单帖都能发投票
- [ ] 引用卡片只读，原帖可投
- [ ] 删除帖子级联删除票数
- [ ] `putRecord` / `applyWrites#update` 不能改投票
- [ ] 配额生效：同时 3 个、每天 5 个
- [ ] 被拉黑/下架帖子不能投票
- [ ] 草稿保存提示投票不会保留
- [ ] 举报预览能看到投票选项
- [ ] 服务端、前端、E2E 测试通过
- [ ] `just check` / `just ci` 通过

## 10. 实现状态

已完成：

- `social.opencampus` lexicons 与前端类型生成
- `polls` / `poll_votes` 迁移（schema version 11）
- 服务端记录校验、配额、结果可见性、投票/提前结束接口
- 删除级联、导入模式、`putRecord` 不可修改保护
- 信息流/详情/通知/引用中的投票展示
- 投票卡片样式对齐 x.com：胶囊选项、结果填充条、选中勾选、最终结果页脚
- 投票与提前结束的前端 mutation 和 `PostShadow` 缓存同步
- Composer 内联投票编辑器、时长选择、组合限制
- 草稿保存提示、举报预览选项、中英文文案
- 服务端 9 组投票测试、前端 reducer/校验/解析测试
- `just check`、`just test` 通过

与原方案的差异：

- Composer 投票编辑采用内联面板，而不是弹窗，避免受 Dialog portal 的受控输入延迟影响。
- Q14 未单独确认，按推荐项实现：显示百分比、总票数、自己的选择，不高亮领先项。
- 投票卡片改为 x.com 式胶囊选项与结果填充条：投票进行中不高亮领先项；截止后最高票使用品牌色填充并加粗，平票时并列高亮。
- Composer 投票布局改为 x.com 式：选项行带左侧图片槽、右侧「+」添加、底部 Poll length 使用系统默认 Picker/select、Remove poll 居中；时长从固定四档放宽到 1 小时–7 天。
- 选项图片已实现（Phase 1–3，待人工验收），详见 [`polls-option-images.md`](./polls-option-images.md)。

仍需人工验收：

- Web/Android 实际点击投票、作者结束、引用卡片只读
- 截止时间到达后的自动刷新
- 多账号/拉黑/审核下架场景的线上验证
