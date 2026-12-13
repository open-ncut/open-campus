# 使用指南

导入名 `dlxy_reader`。用 `SyncConfig` 配参数，`XiaoquanClient` 拉数据，公开类型都在根目录导出。

## 常用方法

| 方法 | 作用 |
| :--- | :--- |
| `fetch()` | 按配置拉时间线 |
| `fetch_timeline(cursor, since_id)` | 翻页或增量拉取 |
| `fetch_timeline_with_progress(...)` | 带进度回调的拉取 |
| `fetch_post_detail(id, fresh_key)` | 拉单帖详情和评论 |
| `fetch_post_comments(id, fresh_key)` | 只拉单帖全部评论 |
| `fetch_post_freshkey(id)` | 查刷新令牌、评论和点赞数 |
| `fetch_topics()` / `fetch_top10()` | 拉话题 / 热门前 10 |

## 常用配置（默认值）

`school_id: 12`（北方工业大学）、`topic_id: 0`（全部）、`pages: 1`、`with_comments: false`、`skip_invalid: false`、`delay: 800ms`、`max_retries: 2`、`token: None`。

## 增量拉取

```rust
let mut cfg = SyncConfig::default();
cfg.with_comments = true;
let page = XiaoquanClient::new(cfg)?.fetch_timeline(None, Some(last_seen_id))?;
```

超时、断连、429 和 5xx 会自动重试（可用 `err.is_retryable()` 判断）。

## 异步项目注意

底层是阻塞请求，在 Tokio 中请用 `tokio::task::spawn_blocking` 包一层。
