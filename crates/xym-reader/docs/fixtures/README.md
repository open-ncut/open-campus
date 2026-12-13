# 脱敏响应样本

本目录保存「校园喵」匿名只读接口的**结构样本**，用于 Rust 离线反序列化单测。

## 脱敏规则

- 所有 `username` 替换为「校园用户A/B/C/D」。
- 所有 `content` 替换为「示例帖子正文（已脱敏）」「示例评论内容（已脱敏）」等。
- 所有 `avatar`、`logo`、`icon`、`images`、`share_image` 替换为 `img.example.com` 占位 URL。
- 学校名替换为「示例大学」，话题名替换为「示例话题」，板块名替换为「示例板块」。
- 用户 id、帖子 id、评论 id、话题 id 保留数值类型，但改为示例值（`1001`、`900001`、`910001`、`920001` 等）。
- 时间固定为 `2026-01-01` 前后的 RFC3339（`+08:00`）。
- 不包含任何真实 `Sid`、`openid`、`cookie`、手机号、微信号或可定位到个人的内容。

## 文件说明

| 文件 | 对应接口 | 关键覆盖 |
| :--- | :--- | :--- |
| `schools.json` | `GET /school` | `list`、`total`、空字符串字段 |
| `timeline.json` | `GET /question` | `top_list` + `list`、多图逗号串、多个话题 |
| `post-detail.json` | `GET /question/detail` | 详情没有嵌套 `school` |
| `answers.json` | `GET /answer` | 根评论、`children` 预览、`total` |
| `answer-children.json` | `GET /answer/children` | 子评论分页、`subject_answer_id` |
| `tags.json` | `GET /tag` | 话题列表与 `total` |
| `tag-detail.json` | `GET /tag/detail` | 单个话题对象 |
| `plates.json` | `GET /plate` | 外链板块与站内板块 |
| `search-hot.json` | `GET /search/hot` | `hot` + `school` 嵌套 |
| `hot-list.json` | `GET /question/hot_list` | `tags:null`、`review_status:3`、无 `total` |
| `user-detail.json` | `GET /user/detail` | 公开用户资料与嵌套 `school` |

## 使用注意

- 这些样本是**手工构造**的稳定结构，不是线上原始响应；字段名和类型按实测响应保持。
- `images` 是逗号分隔字符串，不是数组；`cover_size` 是 `"宽x高"` 或空串。
- `like` / `subscribe` 在匿名响应中是 `{ "id": 0, "subject_id": 0 }`。
- `tags` 在热帖列表中可能为 `null`，解析时应按 `Option<Vec<Tag>>` 处理。
- 时间统一为带 `+08:00` 的 RFC3339，可直接映射到 `chrono::DateTime<Utc>`。
