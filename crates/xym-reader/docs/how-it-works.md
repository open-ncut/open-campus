# 工作原理

## 用到的域名

默认只请求下面的业务 API（可在 `SyncConfig.endpoints` 里改）：

```text
https://xiaoyuancat.com/api/v1
```

图片 URL 由接口直接返回，库不会主动下载。图片 CDN 是 `https://img.xiaoyuancat.com`。

## 关键机制

- **匿名只读**：时间线、详情、评论、话题、学校、板块和热搜都不需要登录，也不发 `Sid` / `Cookie` / `token`。
- **全明文**：业务 API 是普通 JSON，没有字段加密；库不需要 AES/Base64 解密。
- **页码翻页**：`page` 从 1 开始，`size` 控制每页数量。时间线的 `total` 恒为 0，所以用「空列表」判断结束；`next_page` 由客户端根据列表是否满页推算。
- **置顶合并**：第一页请求 `with_top=1` 时，把 `top_list` 放在前面，再合并 `list`，并按帖子 id 去重；`top_list` 成员标记为 `is_pinned`。
- **树形评论**：先拉根评论，再对 `total > children.len()` 的根评论调用 `/answer/children`，最后扁平化并按时间排序。
- **限速与重试**：默认每次请求间隔 `500ms`；超时、断连、429、5xx 自动退避重试。

## 使用边界

- 只拉数据，不做发帖、评论、点赞、订阅、通知已读、资料下载等写操作。
- 不实现登录，不保存 `Sid`、`openid`、`cookie`。
- 搜索、资料库、课程评价、通知、`/user/question` 等需要登录的接口不在本库范围内。

## 接口变更

小程序更新后接口可能变化。先看 [逆向笔记](reverse-engineering.md) 的路径和字段映射，再对照 `docs/fixtures/` 的脱敏结构，最后用 `curl` 确认是 HTTP 状态、API `code` 还是字段类型变化。
