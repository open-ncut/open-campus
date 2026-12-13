# 逆向笔记

只读分析「校园喵」小程序（AppID `wxf92dbebf6ee92e72`，包版本目录 `36`），用于核对接口和字段，不做写操作。核心接口匿名可读，业务 API 全明文。

## 解包要点

PC 微信 4.x 的 `__APP__.wxapkg` 带 `V1MMWX` 加密头：

- 取 `V1MMWX` 之后的 **1024** 字节，用 `PBKDF2-SHA1(AppID, "saltiest", 1000)` 得到 32 字节 Key，AES-256-CBC（IV `the iv: 16 bytes`）解密，取前 **1023** 字节。
- 从偏移 `6 + 1024` 开始，剩余字节与 `ord(AppID[-2])` 异或（本包为 `7`，即 `0x37`）。
- 拼接后是标准 `wxapkg`（首字节 `0xBE`），按大端文件表切出文件。
- 本包 280 个文件、26 个页面，入口 `pages/question/index/index.html`（「本校」时间线）；`app-service.js` 是编译后的 `define(...)` 模块。

## 核心接口

以下均为匿名 `GET`，无需 `Cookie`、`Sid`、`token` 或 `Referer`：

| 能力 | Path | 关键参数 |
| :--- | :--- | :--- |
| 时间线 | `/question` | `page`, `size`, `school_id`, `with_top`, `tag_id` |
| 帖子详情 | `/question/detail` | `id` |
| 热帖 | `/question/hot_list` | `page`, `size`, `school_id` |
| 根评论 | `/answer` | `page`, `size`, `subject_id`, `subject_kind=1` |
| 子评论 | `/answer/children` | 同上，加 `subject_answer_id` |
| 话题列表 / 详情 | `/tag`, `/tag/detail` | `page`, `size`, `school_id` / `id` |
| 学校列表 / 详情 | `/school`, `/school/detail` | `page`, `size` / `id` |
| 板块导航 | `/plate` | `school_id` |
| 热搜词 | `/search/hot` | `school_id` |
| 用户主页 | `/user/detail` | `id` |

- `school_id` 由 `/school` 获取，实测 15 所，ID 为 `1..7, 9..16`，不连续。
- 搜索（`word=`）、通知、资料库、课程评价、`/user/question` 等需要登录态 `Sid`，不在只读库范围内。
- 写接口（发帖、评论、点赞、订阅等）未分析、未实现。

## 分页与置顶

- 页码从 **1** 开始；`/tag`、`/answer`、`/school` 的 `total` 可信，`/question` 的 `total` 恒为 `0`，只能按空列表停止；`/question/hot_list` 没有 `total`。
- 第一页 `with_top=1` 时响应可能带 `top_list`；合并逻辑是 `top_list + list`，按 id 去重，并标记 `is_pinned`。
- `tag_id` 用于按话题过滤；`word` 搜索需要登录。
- 评论按 `subject_answer_id` 分层：根评论为 `0`，子评论为根评论 id。根评论带 `children` 预览和子评论总数 `total`。

## 字段映射

- `id`、`subject_id` 等数字 id 在库内转成字符串；`user.username` 为空时作者回退 `"匿名同学"`。
- `images` 是逗号分隔字符串，库内拆成 `Vec<String>`；`tags` 可能为 `null`。
- `created_at` / `updated_at` 是带 `+08:00` 的 RFC3339，库内转成 UTC。
- 帖子没有标题，`title` 恒为 `None`；`topic_id` 取第一个 `tags[].id`。
- `hot` 由 `hot_score` 四舍五入；`fresh_key` 恒为 `0`，仅为兼容 `dlxy-reader`。
- 详情接口只有 `school_id`，没有嵌套 `school`；列表和热帖接口可能带 `school`。

## 加解密

只有包容器 `V1MMWX` 加密。业务 API 是明文 JSON：无字段加密、无 Base64 包裹、无签名、无时间戳/nonce。图片是普通 HTTPS URL。因此本库不需要实现任何解密逻辑。

## 错误码

统一信封为 `{"code":200,"msg":"ok","data":...}`，错误时 `data` 为 `null`。

| HTTP | `code` | 场景 |
| :--- | :--- | :--- |
| 400 | `400` | 参数校验失败 |
| 400 | `40201` | 学校缺失或不匹配 |
| 401 | `401` | 未登录 / 无权限 |
| 404 | `404` | 学校、帖子或热搜记录不存在 |

## 脱敏样本

`docs/fixtures/` 下 11 个手工脱敏 JSON，覆盖上述接口的字段结构，可直接用于离线反序列化测试。说明见 [`fixtures/README.md`](fixtures/README.md)。

## 未决问题

- 搜索全部需要登录，匿名搜索不可用。
- `/user/question` 匿名仍返回 `40201`，推测需要会话中的学校上下文。
- `/question` 的 `total` 恒为 0；当前 15 所学校的 `top_list` 都为空，置顶帖原始字段尚未观察到。
- `/plate` 是外链/站内导航入口，不是帖子分类；帖子没有 `plate_id`。
- 限流、风控和图片长期有效性未做压力测试。
