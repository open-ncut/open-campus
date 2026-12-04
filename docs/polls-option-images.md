# 投票选项图片实施方案

- 状态：Phase 1–3 已实现并通过自动化测试；Phase 4 冒烟通过；待人工验收
- 关联：[`decisions-polls.md`](./decisions-polls.md)、[`polls-implementation.md`](./polls-implementation.md)
- 范围：`open-campus/server`（Rust + SQLite）与 `open-campus/social-app`（Expo/RN）
- 目标：在现有原生投票上增加“每个选项一张图片”，交互和视觉对齐 X（Twitter）的图片投票

## 1. 对齐 X 的行为

X 在 2026-02-03 向所有用户开放了图片投票。按当前产品行为，本方案确定：

- 投票仍是 2–4 个选项、单选、一人一票、不可改票。
- 每个选项最多 1 张图片，最多 4 张。
- 选项文字仍然必填，最多 25 个字素；图片是补充，不替代文字。
- 投票进行中且当前用户未投票时，图片以较大的图块展示，选项整体可点击。
- 投票后或截止后，图片缩小为缩略图，同排显示百分比、票数和自己的选择。
- 已发布的投票不可编辑，图片同样不可替换或删除。
- 图片只作为投票选项的一部分，不改变“投票帖不能同时带帖子级图片、视频、GIF、引用或链接卡片”的限制。

> 说明：X 的帮助页仍保留“Photos cannot be included in an X Poll”的旧说明，但产品端已支持图片投票。本方案以产品行为为准。

## 2. 数据模型

### 2.1 记录格式

扩展 `social.opencampus.embed.poll` 的 `option`，增加可选的 `image`：

```json
{
  "$type": "social.opencampus.embed.poll",
  "options": [
    {
      "text": "一食堂",
      "image": {
        "image": {
          "$type": "blob",
          "ref": { "$link": "bafkrei..." },
          "mimeType": "image/jpeg",
          "size": 284133
        },
        "aspectRatio": { "width": 1200, "height": 900 }
      }
    },
    { "text": "二食堂" }
  ],
  "closesAt": "2026-12-04T12:00:00.000Z"
}
```

Lexicon 变更：

```json
{
  "option": {
    "type": "object",
    "required": ["text"],
    "properties": {
      "text": {
        "type": "string",
        "maxGraphemes": 25,
        "maxLength": 100
      },
      "image": {
        "type": "ref",
        "ref": "#optionImage"
      }
    }
  },
  "optionImage": {
    "type": "object",
    "required": ["image"],
    "properties": {
      "image": {
        "type": "blob",
        "accept": ["image/jpeg", "image/png", "image/webp"],
        "maxSize": 2000000
      },
      "aspectRatio": {
        "type": "ref",
        "ref": "app.bsky.embed.defs#aspectRatio"
      }
    }
  }
}
```

约束：

- `text` 仍必填，去首尾空白后 1–25 个字素，不能包含换行，选项之间不能重复。
- `image` 可选；每个选项最多 1 个，整个投票最多 4 个。
- 只接受 JPEG、PNG、WebP；服务端硬上限 2 MB。GIF/动图、视频不做。
- `aspectRatio` 可选；存在时宽高必须是正整数，前端缺省按 1:1 处理。
- 图片必须引用本实例 `blobs` 表中存在、MIME 为允许图片类型且大小合法的 blob；不校验 `uploader_did`，因为 `blobs` 内容寻址并会被去重，与现有图片帖一致。
- 投票记录仍然只放在帖子 `embed` 顶层，不能嵌套进 `recordWithMedia`。

### 2.2 视图格式

扩展 `social.opencampus.embed.poll#viewOption`：

```json
{
  "$type": "social.opencampus.embed.poll#view",
  "options": [
    {
      "text": "一食堂",
      "image": {
        "thumb": "https://campus.example/blobs/bafkrei...",
        "fullsize": "https://campus.example/blobs/bafkrei...",
        "aspectRatio": { "width": 1200, "height": 900 }
      }
    },
    { "text": "二食堂", "votes": 8 }
  ],
  "totalVotes": 20,
  "closesAt": "2026-12-04T12:00:00.000Z",
  "isClosed": false,
  "showResults": true,
  "viewerVote": 0
}
```

规则：

- 未投票且未截止时仍然不返回 `votes`、`totalVotes`、`viewerVote`，但返回选项图片。
- `image` 只在 blob 存在且类型合法时返回；否则省略，文字选项照常渲染。
- `thumb` 和 `fullsize` 暂时指向同一个本地 blob URL。当前服务端没有缩略图生成器，先靠上传时压缩控制体积。
- 图片 URL 必须来自 `cfg.local_asset_url()`，前端还会用 `resolveLocalAssetUrl()` 做二次校验，拒绝任意外链。

### 2.3 兼容与迁移

- 旧投票记录没有 `image`，解析和渲染完全不变。
- 新记录被旧客户端读取时，旧客户端会忽略未知的 `image` 字段，只显示文字。
- 不需要新的 SQLite 迁移：投票定义仍在 `post_records.record_json`，图片文件仍在现有 `blobs` 表。
- 仓库导出会保留 blob 引用；实例迁移必须同时迁移 blob 存储。与现有图片帖一致，blob 缺失时视图会静默省略图片，文字仍可用。
- 草稿仍然不保存投票，因此也不保存选项图片（沿用 D11）；保存草稿时继续提示“投票不会随草稿保存”。

## 3. 服务端实现

### 3.1 记录校验

修改 `server/src/xrpc/poll.rs`：

- `validate_record` 增加 `conn` 参数，用于校验 blob：
  ```rust
  validate_record(
      conn: &Connection,
      record: &Value,
      created_at: &str,
      mode: WriteMode,
  ) -> XrpcResult<Option<PollMeta>>
  ```
- `parse_options` 从 `Vec<String>` 改为 `Vec<PollOptionRecord>`：
  ```rust
  struct PollOptionRecord {
      text: String,
      image: Option<PollImageRef>,
  }

  struct PollImageRef {
      cid: String,
      width: Option<u32>,
      height: Option<u32>,
  }
  ```
- 新增 `validate_option_image`：
  - 读取 `image.image.ref.$link`，校验是合法 CID。
  - 查询 `blobs`：
    ```sql
    SELECT mime_type, size FROM blobs WHERE cid = ?1
    ```
  - 只校验 blob 存在、`mime_type` 在 `image/jpeg`、`image/png`、`image/webp` 中，以及 `size` 大于 0 且不超过 2,000,000；不校验 `uploader_did`，因为 `blobs` 内容寻址并会被去重，与现有图片帖一致。
  - `aspectRatio` 存在时宽高必须大于 0 且不超过合理上限（例如 10000）。
- 错误处理：
  - `Create`：任何图片非法都返回 `PollInvalid`，并在 message 中说明是哪个选项、哪类问题。
  - `Import`：图片非法时记录 warning，丢弃该选项的图片但保留文字和整个投票；不要因为一张历史图片阻断整个仓库导入。
- `save_post` 在调用 `poll::validate_record` 时传入 `conn`。
- `insert_poll` 不需要改；图片信息只保存在记录里。

### 3.2 视图组装

`poll::view` 增加 `cfg: &Config` 参数，因为需要生成 blob URL。调用点同步修改：

- `server/src/xrpc/post_features.rs::embed_view`
- `server/src/xrpc/poll.rs::vote_poll`
- `server/src/xrpc/poll.rs::end_poll`

把原来的 `view_options(embed) -> Option<Vec<String>>` 改成返回带图片引用的选项列表：

```rust
struct ViewOptionRecord {
    text: String,
    cid: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}
```

组装每个选项时：

1. 读取 `text`。
2. 如果存在 `image.image.ref.$link`，调用 `post_features::local_image(conn, cfg, ...)` 确认 blob 存在且是图片。
3. 存在时生成：
   ```json
   {
     "thumb": url,
     "fullsize": url,
     "aspectRatio": { "width": w, "height": h }
   }
   ```
4. `aspectRatio` 缺失时不输出，前端按 1:1 处理。
5. 图片缺失或非法时只省略 `image`，不影响选项和票数。

`showResults` 逻辑不变。图片在 `showResults=false` 时也要返回，因为投票前需要展示大图。

### 3.3 审核与安全

- 只返回本地 blob URL，不接受记录里的任意外链，避免客户端自动请求外部地址。
- 服务端校验图片 MIME 和大小，避免把视频、GIF 或超大文件塞进投票。
- 投票图片继承帖子级内容审核：帖子被下架时，投票视图也不再出现在正常信息流；投票接口继续沿用 `ensure_post_not_removed` 和 `blocked_post` 检查。
- v1 不做选项级 label；图片和文字共用帖子的 `contentView` 审核结果。
- 删除帖子仍然只级联删除 `polls` 和 `poll_votes`；blob 清理沿用现有媒体 blob 的生命周期，不在本次范围内。
- 举报预览需要能看到图片，避免审核员只看到文字。

## 4. 前端实现

### 4.1 类型与草稿

修改 `social-app/lexicons/social/opencampus/embed/poll.json` 后执行：

```bash
cd social-app
pnpm lexicons:generate
```

修改 `social-app/src/view/com/composer/state/composer.ts`：

```ts
export type PollOptionDraft = {
  text: string
  image?: ComposerImage
}

export type PollDraft = {
  options: PollOptionDraft[]
  durationSeconds: number
}
```

同步修改所有把 `poll.options` 当作 `string[]` 的地方：

- `social-app/src/view/com/composer/poll/PollComposer.tsx`
- `social-app/src/view/com/composer/poll/validation.ts`
- `social-app/src/view/com/composer/state/composer.test.ts`
- `social-app/src/lib/api/index.ts`

`embed_update_poll` 继续接收完整 `PollDraft`，图片的增删改由 `PollComposer` 组装新的 `PollDraft` 后调用 `onChange`。不需要新增 reducer action。

### 4.2 Composer 编辑器

修改 `PollComposer.tsx`：

- 每个选项左侧的 48×48 图片槽从“占位提示”变成真实入口：
  - 没有图片：显示图片图标，点击打开系统相册。
  - 有图片：显示缩略图，右上角显示移除按钮；点击缩略图可替换。
- 选图流程：
  1. `openPicker({ selectionLimit: 1, allowsMultipleSelection: false })`
  2. `createComposerImage({ path, width, height, mime })`
  3. 更新对应选项的 `image`
- 预览使用 `image.transformed?.path ?? image.source.path`，和帖子媒体预览一致。
- 移除图片只清空 `image`，不删除文字。
- 文字仍按现有规则校验；图片存在但文字为空仍然无效。
- 无障碍：
  - 图片槽 label：`Add image to option {n}` / `Change image for option {n}`。
  - 移除按钮 label：`Remove image from option {n}`。
  - 选项文字继续作为图片的 alt 文案。
- 新增文案：
  - `Add image to option {n}`
  - `Change image for option {n}`
  - `Remove image from option {n}`
  - `Uploading poll images…`
  - `Poll option image is too large`
- 移除现有“Poll option images aren't supported yet”的 toast。

`isPollValid` 改为读取 `option.text`，并增加可选的图片校验：

- 图片 MIME 必须是 JPEG/PNG/WebP。
- 图片压缩前允许较大，但发布时统一压缩；编辑器只做类型和存在性校验。

### 4.3 发布时上传

修改 `social-app/src/lib/api/index.ts::resolveEmbed` 的 poll 分支：

- 从同步构造改为异步上传。
- 对每个带图片的选项并行执行：
  ```ts
  const { path, width, height, mime } = await compressImage(
    option.image,
    IMAGE_SIZE_CONFIG_POLL_OPTIONS,
  )
  const res = await uploadBlob(pdsClient, path, mime)
  ```
- 生成的选项：
  ```ts
  {
    text: option.text.trim(),
    ...(image
      ? {
          image: {
            image: res.blob,
            aspectRatio: { width, height },
          },
        }
      : {}),
  }
  ```
- 上报进度：`onStateChange?.(t\`Uploading poll images…\`)`。
- 任何一张图上传失败都让发布失败，保留 Composer 内容和草稿，用户可重试。
- 新增常量到 `src/lib/constants.ts`：
  ```ts
  export const IMAGE_SIZE_CONFIG_POLL_OPTIONS = {
    maxDimension: 1600,
    maxSize: 1000000,
  }
  ```
  投票选项图片最终展示尺寸不大，压缩到约 1 MB 可以显著降低信息流加载压力；服务端仍保留 2 MB 硬上限。

### 4.4 投票卡片

修改 `social-app/src/components/Post/Embed/PollEmbed.tsx`，按 `showResults` 分成两种布局。

#### 未投票且未截止（`showResults=false`）

- 如果所有选项都没有图片：保持现有胶囊按钮布局，不改。
- 只要任意选项有图片：使用大图选项网格。
  - 2 列网格，选项数为奇数时最后一项跨满两列。
  - 每个选项是一张可点击卡片：1:1 图片，`contentFit="cover"`，圆角，文字在图片下方。
  - 没有图片的选项显示纯文字卡片，保持同一网格对齐。
  - 点击整张卡片投票，不额外确认。
  - 引用卡片/只读场景下卡片不可点击，底部提示“Open the original post to vote”。

#### 投票后或截止后（`showResults=true`）

- 保持现有结果行：背景填充条、文字、百分比、总票数、自己的勾选。
- 有图片的选项在文字左侧显示 36×36 圆角缩略图。
- 结果行高度从 48 调整为 56，保证缩略图和两行文字/百分比不拥挤。
- 填充条仍在最底层，图片和文字在填充条上方。
- 截止后最高票的加粗和品牌色填充规则保持不变。

#### 图片加载与降级

- 图片地址先经过 `resolveLocalAssetUrl()`，不是本地 blob 就不渲染。
- 图片加载失败或字段缺失时，退回纯文字选项，不阻塞投票。
- `thumb` 和 `fullsize` 当前相同，直接使用 `thumb` 即可。
- 不在投票卡片里打开 lightbox；点击图片区域等于投票，避免和主交互冲突。

#### 审核与无障碍

- 在 `social-app/src/components/Post/Embed/index.tsx` 的 `case 'poll'` 外包一层 `ContentHider`：
  ```tsx
  <ContentHider
    modui={rest.moderation?.ui('contentView')}
    activeStyle={[a.mt_sm]}>
    <PollEmbed embed={embed} {...rest} />
  </ContentHider>
  ```
- 选项图片使用选项文字作为 `accessibilityLabel`；结果状态同时朗读百分比和票数。
- 不依赖颜色区分自己的选项，继续使用勾选图标。

### 4.5 举报预览

修改 `social-app/src/screens/ModerationInbox/components/ReportSubjectPreview/PostSubjectPreview.tsx`：

- 选项行从纯文字改为“缩略图 + 文字”。
- 如果报告记录里存在 `option.image.image.ref.$link`，用：
  ```ts
  resolveLocalAssetUrl(`cid:${cid}`)
  ```
  生成同源 blob URL。
- 如果已有帖子视图，优先使用视图里的 `option.image.thumb`。
- 图片缺失时只显示文字，保持现有行为。

### 4.6 缓存与交互

- `PostShadow` 的 `poll` 字段已经是整个 `poll#view`，图片字段会随投票/结束接口返回的新视图一起更新，不需要额外缓存字段。
- 投票后 `showResults` 从 `false` 变成 `true`，同一组件会从大图网格切换为结果行；这是一次正常重新渲染。
- 截止定时刷新逻辑不变。
- 引用卡片只读逻辑不变。

## 5. 测试计划

### 5.1 服务端

在 `server/tests/xrpc_core/polls.rs` 增加：

1. 创建带 1–4 张选项图片的投票，视图返回 `text` 和 `image`。
2. 未投票且未截止时仍不返回票数，但返回选项图片。
3. 投票后返回图片、票数、百分比相关字段和 `viewerVote`。
4. 选项图片 blob 不存在：创建返回 `PollInvalid`；导入时丢弃图片但保留投票。
5. MIME 不是 JPEG/PNG/WebP：创建返回 `PollInvalid`。
6. 图片超过 2 MB：创建返回 `PollInvalid`。
7. 不同用户先后上传完全相同字节的图片（`blobs` 内容寻址去重，`uploader_did` 仍指向先上传用户）：后上传用户创建带该 blob 的图片投票成功，视图返回图片。
8. `aspectRatio` 非法：创建返回 `PollInvalid`；导入时丢弃图片但保留投票。
9. `putRecord` / `applyWrites#update` 修改带图片的投票：返回 `PollImmutable`。
10. 删除帖子后投票和票数级联删除，图片不再出现在视图中。
11. 旧记录（无图片）继续正常创建和渲染。
12. 仓库导入历史投票：图片存在时正常返回；blob 缺失时文字选项仍可用。

### 5.2 前端

- `composer.test.ts`：
  - 添加投票初始化为 `PollOptionDraft[]`。
  - 加图、换图、删图。
  - 图片存在但文字为空时 `isPollValid=false`。
  - 添加图片不会解除“投票不能和帖子媒体共存”的限制。
  - 草稿序列化仍然不包含投票和选项图片。
- `lib/api` 测试：
  - 带图片的 poll draft 会逐项调用压缩和上传。
  - 生成的记录包含正确的 blob 引用和 aspectRatio。
  - 没有图片时保持原来的记录形状。
- `PollEmbed.test.tsx`：
  - 无图片时保持现有胶囊按钮布局。
  - 有图片且未投票时显示大图网格。
  - 投票后显示缩略图结果行和百分比。
  - 截止后显示结果行，最高票样式正确。
  - 引用卡片只读且提示打开原帖。
  - 图片缺失/加载失败时退回文字。
- `PostSubjectPreview` 测试：选项图片能显示缩略图，blob 缺失时只显示文字。
- `parseEmbed` 测试：带图片的 poll view 能正确识别。

### 5.3 端到端与手动

- `just smoke-isolated` 增加图片投票 XRPC 流程：上传小图 → 创建投票 → 投票 → 结果。
- `just e2e` 可选增加图片投票片段。
- 手动验证：
  - Web/Android 选图、换图、删图。
  - 发帖前大图网格，投票后缩略图结果行。
  - 引用卡片只读。
  - 截止后自动刷新。
  - 弱网/上传失败可重试。
  - 举报预览能看到图片。

## 6. 分阶段实施

### Phase 1：协议与服务端

- 修改 poll lexicon。
- 服务端校验 blob 存在、MIME、大小（不校验 `uploader_did`，因为 `blobs` 内容寻址并会被去重，与现有图片帖一致）。
- 视图返回 `image`。
- 服务端测试。
- 交付：XRPC 能创建和返回带图片的投票，旧记录不变。

### Phase 2：Composer 与发布

- `PollDraft` 改为对象选项。
- 图片选择、预览、替换、移除。
- 发布时压缩和上传。
- Composer/API 测试。
- 交付：Web/Android 可以创建带图片的投票。

### Phase 3：展示与审核

- `PollEmbed` 大图网格和结果缩略图。
- `ContentHider` 接入。
- 举报预览缩略图。
- 文案和无障碍。
- 组件测试。
- 交付：信息流、详情、通知、引用卡片都能正确展示图片投票。

### Phase 4：验收与打磨

- E2E、性能、弱网、上传失败重试。
- 移动端手动验收。
- 更新 `polls-implementation.md` 的“后续可做”和验收清单。

## 7. 风险与取舍

| 风险 | 影响 | 处理 |
| --- | --- | --- |
| 信息流一次加载 4 张大图 | 流量和内存上升 | 上传压缩到约 1 MB、展示用 1:1 裁切；后续可加服务端缩略图 |
| 投票图片让卡片变高 | 信息流密度下降 | 只在有图片时使用大图网格；投票后自动收缩为结果行 |
| blob 迁移缺失 | 换实例后图片消失 | 文字仍可渲染；文档写明迁移需复制 blob 存储 |
| 旧客户端不认图片 | 只看到文字选项 | 可接受；记录结构向后兼容 |
| 审核只覆盖帖子级 | 选项图片可能漏检 | 图片继承帖子 `contentView`；举报预览展示图片；后续再评估选项级标签 |
| 草稿丢投票 | 图片也要重新添加 | 沿用 D11 提示；不扩展上游草稿 schema |
| 上传失败 | 发布中断 | 保留 Composer 内容和已选图片；提示重试 |
| 选项图片重复 | 可能出现重复图 | v1 不强行去重；文字重复仍然阻止 |

## 8. 验收清单

- [x] 2–4 个选项，每个选项可选 1 张图片，最多 4 张。
- [x] 选项文字仍必填，1–25 个字素，选项不重复。
- [x] 只接受 JPEG/PNG/WebP，服务端硬上限 2 MB。
- [x] 未投票且未截止时显示大图选项卡片，不泄露票数。
- [x] 投票后图片缩小为缩略图，显示百分比、总票数和自己的选择。
- [x] 截止后所有人看到结果，最高票样式正确。
- [x] 引用卡片只读，提示打开原帖投票。
- [x] 图片缺失或加载失败时退回文字选项。
- [x] 投票帖仍不能和帖子级媒体、引用、链接卡片共存。
- [x] 已发布投票不能修改，包括图片。
- [x] 删除帖子级联删除票数；图片视图随 blob 缺失降级。
- [x] 举报预览能看到选项图片。
- [x] 草稿保存提示投票（含图片）不会保留。
- [x] 服务端单测、前端单测与隔离冒烟通过（`just check` / `just test` / `just smoke-isolated`）。
- [ ] Web/Android 端选图、换图、删图、大图网格与结果缩略图视觉验收（含可选 `just e2e`）。
- [ ] 弱网/上传失败重试、多账号交互、截止后自动刷新与举报预览人工验收。

## 9. 待确认

- 选项图片是否需要在投票结束后支持点击查看大图。本方案 v1 不做，避免和投票/结果交互冲突。
- 是否需要服务端生成缩略图。本方案先用上传压缩，后续图片量大再引入。
- 是否需要把选项图片送入自动标签器。当前沿用 D12，不进入 FTS/标签器，由举报和人工审核兜底。
- 是否需要单独的图片配额。当前沿用 blob 生命周期和帖子级限额，不新增投票图片配额。

## 10. 实现状态

已完成：

- **协议与服务端**：扩展 `social.opencampus.embed.poll` lexicon（`option.image`、`optionImage`、`viewOption.image`、`viewImage`）；`server/src/xrpc/poll.rs` 实现选项图片 CID、`aspectRatio`、blob 存在性、MIME（JPEG/PNG/WebP）与 2 MB 上限校验，并在导入模式下降级丢弃无效/缺失图片；`poll::view` 组装本地 blob URL（`thumb` / `fullsize`）且在投票前隐藏票数的同时正常返回图片。
- **Composer 与发布**：`PollDraft.options` 升级为 `PollOptionDraft[]`；`PollComposer` 接入选项图片选择、预览、替换、移除与无障碍文案；`resolveEmbed` 在发布时按 `IMAGE_SIZE_CONFIG_POLL_OPTIONS`（1600px / 1 MB）压缩并并行上传选项图片，上传失败时阻断发布并保留编辑器状态；草稿保存保持丢弃投票并提示。
- **投票展示与审核**：`PollEmbed` 实现未投票大图选项网格与投票/截止后 36×36 缩略图结果行（行高 56），图片 URL 经 `resolveLocalAssetUrl()` 校验，缺失或加载失败时降级为文字；`Embed/index.tsx` 为 `poll` 外包 `ContentHider`（`contentView`）。
- **举报预览**：`PostSubjectPreview` 支持投票选项 32×32 缩略图（优先使用帖子视图 `image.thumb`，缺失时回退记录 `cid:<link>`，加载失败退回纯文字）。
- **测试与冒烟**：服务端 `server/tests/xrpc_core/polls.rs` 覆盖带图投票创建/读取/投票/去重 blob/校验拒绝/不可更新/导入降级/旧投票兼容；前端覆盖 `composer.test.ts`、`validation.test.ts`、`poll-embed.test.ts`、`PollEmbed.test.tsx`、`post.test.ts`、`PostSubjectPreview.test.tsx`；`scripts/smoke.py` 新增图片投票真实 HTTP 冒烟（上传 blob → 创建图片投票 → `getPosts` 校验隐藏票数与图片 URL → `votePoll` → `endPoll`）。

与原方案的差异：

- 3 选项时最后一张卡片跨两列，图片容器用 2:1 比例，避免全宽 1:1 过高。
- 无图投票保持原胶囊布局；有图投票全部图片失效时回退胶囊布局。
- 不校验 `blob.uploader_did`（内容寻址去重，见现有实现）。
- Composer 不对源文件 MIME 做前置拒绝，发布时统一压缩为 JPEG。
- 不做 lightbox、不做服务端缩略图、不做选项级 label。

仍需人工验收：

- Web/Android 端选图、换图、删图及相册权限/键盘交互。
- 大图网格（2/3/4 选项与混合有无图）和投票后 36px 缩略图结果行的视觉效果。
- 弱网及图片上传失败后的重试体验（确认 Composer 文案与已选图片保留）。
- 多账号投票、作者提前结束、引用卡片只读以及截止时间到达后的自动刷新。
- 举报预览缩略图与帖子审核隐藏（`ContentHider`）的线上联调验证。
