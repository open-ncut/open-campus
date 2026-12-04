# PWA 安装

本仓库的 Web 前端支持把站点安装到移动端主屏幕。当前只实现「可安装」，不包含离线缓存和 Web Push。

## 组成

- `social-app/public/manifest.webmanifest`：应用名称、启动地址、图标和独立窗口配置。
- `social-app/public/icons/`：192、512、maskable 512 和 iOS 180 图标。
- `social-app/public/index.html`：manifest、iOS meta 和 apple-touch-icon。
- `deploy/closed/nginx.conf`：manifest 的 JSON MIME 类型，以及 `manifest`、`index.html` 的 no-cache 响应头。

CSP 已经包含 `manifest-src 'self'`，不需要为安装额外放宽策略。

## 更新图标

图标由原生应用图标生成，提交到仓库，生产构建不需要 ImageMagick：

```bash
cd social-app
./scripts/generate-pwa-icons.sh
```

更换品牌图标后重新运行脚本，并检查 maskable 图标在 Android 自适应图标裁切下的安全区。

## 部署要求

- 站点必须通过 HTTPS 访问；`localhost` 例外，局域网 IP + HTTP 不满足安装条件。
- `manifest.webmanifest` 必须返回 `application/manifest+json`。nginx 配置通过 `types` 和 `default_type` 显式声明。
- `manifest.webmanifest` 和 `index.html` 使用 `expires -1` 禁止缓存，保证发布后浏览器能读到新的安装元数据。
- 手机真机验证建议使用 staging 或带 HTTPS 的隧道，不要直接访问开发机的局域网地址。

## 验收

Android Chrome：

- 地址栏出现安装图标，或菜单中出现「安装应用」。
- 安装后从主屏幕启动，使用独立窗口，没有浏览器地址栏。
- 图标、名称和启动页背景正确。

iOS Safari：

- 分享菜单中有「添加到主屏幕」。
- 安装后使用独立窗口，顶部状态栏和刘海安全区正常。
- 图标不是默认的网页截图。

开发检查：

```bash
just check
just build-web-fast
```

`scripts/check-closed-web.sh --dist` 会检查导出的 manifest、图标和页面引用。

## 暂不包含

- Service Worker 离线缓存：需要单独设计缓存边界，不能缓存 `/xrpc`、`/blobs`、`/plc` 和私信数据。
- Web Push：需要访问浏览器推送服务，与封闭部署的出网限制冲突，应复用或扩展 `push-relay` 后单独实现。
- `share_target`：从其他应用分享内容进入发帖框，需要新增路由和前端处理。
