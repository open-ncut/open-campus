# 使用指南

导入名 `xym_reader`。用 `SyncConfig` 配参数，`XymClient` 拉数据，公开类型都在根目录导出。

## 常用方法

| 方法 | 作用 |
| :--- | :--- |
| `fetch()` | 按配置拉时间线，只返回帖子 |
| `fetch_timeline(start_page, since_id)` | 页码翻页 / 增量拉取 |
| `fetch_timeline_with_progress(...)` | 带进度回调的拉取 |
| `fetch_post_detail(id)` | 拉单帖详情和全部评论 |
| `fetch_post_comments(id)` | 只拉单帖全部评论 |
| `fetch_topics()` / `fetch_topic_page(page, size)` | 拉话题 |
| `fetch_topic_detail(id)` | 拉话题详情 |
| `fetch_hot_posts()` / `fetch_hot_page(page, size)` | 拉热帖 |
| `fetch_schools()` / `fetch_school_detail(id)` | 拉学校 |
| `fetch_plates()` | 拉板块 / 分区导航 |
| `fetch_search_hot()` | 拉热搜词与所属学校 |

## 常用配置（默认值）

`school_id: 3`（北方工业大学）、`tag_id: None`、`pages: 1`、`page_size: 20`、`with_top: true`、`with_comments: false`、`all_comment_pages: true`、`max_comment_pages: 20`、`max_child_comment_pages: 20`、`skip_invalid: false`、`delay: 500ms`、`max_retries: 2`、`timeout: 15s`。

`endpoints.api_base` 默认 `https://xiaoyuancat.com/api/v1`，一般不用改。

## 分页与增量

时间线是**页码分页**，不是游标：

```rust
let first = client.fetch_timeline(None, None)?;
if let Some(next) = first.next_page {
    let second = client.fetch_timeline(Some(next), None)?;
}
```

增量拉取时传 `since_id`：

```rust
let page = client.fetch_timeline(None, Some(last_seen_id))?;
```

- 非置顶帖 `id <= since_id` 时跳过，并停止继续翻页。
- 置顶帖即使 id 很旧也会保留。
- `next_page` 为 `None` 表示本次已到末尾或已触达 `since_id`。

## 评论

`fetch_post_detail` / `fetch_post_comments` 会先分页拉根评论，再对 `total > children.len()` 的根评论拉 `/answer/children`，最后扁平化并按时间排序。`parent_id` 指向根评论，`reply_to` 来自 `to_username`。设置 `all_comment_pages = false` 时只使用接口返回的 `children` 预览。

## 字段说明

- `images` 已从逗号分隔字符串拆成 `Vec<String>`；作者名空时回退 `"匿名同学"`。
- `created_at` / `updated_at` 是 UTC 的 `DateTime<Utc>`，服务端原始时区为 `+08:00`。
- `title` 恒为 `None`；`topic_id` 取第一个话题，`tags` 保留全部话题名。
- `hot` 是 `hot_score` 四舍五入后的整数；`fresh_key` 恒为 `0`，仅为兼容 `dlxy-reader`。
- `school_id`、`view_count`、`share_image`、`cover_size`、`review_status` 保留原始信息。

## 错误与重试

- `Error::is_retryable()` 对超时、连接失败、429、5xx 返回 `true`。
- 401、404、参数错误和 JSON 解析错误不重试。
- HTTP 401/404 如果响应体是标准 JSON，会映射成 `Error::Api`，保留服务端 `code` / `msg`。

## 异步项目注意

底层是阻塞请求，在 Tokio 中请用 `tokio::task::spawn_blocking` 包一层。
