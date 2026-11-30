# 封闭模式

open-campus API 默认隔离在回环网络。外部内容由 [`campus-sync`](https://github.com/open-ncut/campus-sync) 在同步时下载，客户端读取本地副本。部署可选的原生推送使用独立中继访问 APNs 或 FCM。

## 媒体

- 后端只从 `/blobs/<cid>` 提供文件，不提供 `/proxy/image`。
- 外部图片、头像、校徽由 `campus-sync` 下载、校验后写入本地 Blob，数据库只存 CID；失败就丢弃或显示占位。
- 迁移认领评论由 `campus-sync` 写入 `claim_verifications`，后端只读。
- 1–4 图用 `app.bsky.embed.images`，5–20 图用 `app.bsky.embed.gallery`，视图保持原 Embed 形态。

## 前端

- `EXPO_PUBLIC_OPEN_CAMPUS_CLOSED` 默认开启，设为 `false`/`0` 才关闭。
- 统一守卫 `localAsset.ts` 只放行同源 Blob、CID 和本地预览；外部 `http(s)` 媒体一律拒绝并显示占位，链接卡片和文本仍显示，只有点击时才打开浏览器。
- CSP 默认只放行同源、`blob:`、`data:` 和本地 loopback，禁止内联脚本、iframe 和外部连接；生产 edge 再收紧。
- 关闭 cardyb、GIF 搜索、外部视频、embed 脚本、GrowthBook、Sentry 和地理定位；`CHAT_SERVICE` 指向本地。
- `EXPO_NO_METRO_LAZY=1` 避免 Metro 的 `eval()` 被 CSP 拦截，`just dev` 已设置。

## 检查与升级

`./scripts/check-closed-web.sh` 检查 CSP、内联脚本、Bluesky CDN 域名和 `/proxy/image`，已接入 `just check` 和 CI。

旧库先跑 `just sync-backfill --dry-run`、`just sync-backfill`、`just audit`；`audit` 必须为 0 个外链或缺失引用。
