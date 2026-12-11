# Open Campus

[![CI](https://github.com/open-ncut/open-campus/actions/workflows/ci.yml/badge.svg)](https://github.com/open-ncut/open-campus/actions/workflows/ci.yml)

基于 [Bluesky](https://github.com/bluesky-social/social-app) 的轻量校园社交软件。后端是 Rust ATProto XRPC 服务，前端是 [social-app](https://github.com/open-ncut/social-app)（Expo Web），校园内容由 [campus-sync](https://github.com/open-ncut/campus-sync) 同步。

## 特性

- 多校信息流：支持哆啦校圈、校园喵，可随时增减学校。
- 媒体封闭：外部图片只存本地 Blob，运行时不访问外部图床。
- 出网隔离：生产部署用 systemd（可选 nftables）限制出网，可直接验证。
- 账号找回：注册邮箱接收验证码重置密码，重置后旧会话失效。
- 一键开发：`just dev` 同时启动后端和 Web。

## 快速开始

```bash
git clone --recursive https://github.com/open-ncut/open-campus.git
cd open-campus
just dev
```

后端在 `http://localhost:3000`，前端在 `http://localhost:8081`；端口可用 `OPEN_CAMPUS_PORT`、`OPEN_CAMPUS_WEB_PORT` 覆盖。运行 `just` 查看全部命令。

## 文档

- [封闭模式](docs/closed-mode.md)：媒体与前端如何隔断外网。
- [全站登录可见](docs/decisions-login-required-sitewide.md)：匿名零内容、ATProto 读关闭、Blob 会话鉴权与邀请制。
- [本地开发](docs/development.md)：常用命令、调试接口和环境变量。
- [可信认证者运维](docs/trusted-verifier.md)：`trusted_verifiers` 名单管理、审计查询与事故清场。
- [网页管理后台运维](docs/admin-console.md)：管理员名单管理、后台登录与使用（决策见[网页管理后台决策记录](docs/decisions-admin-console.md)）。
- [PWA 安装](docs/pwa.md)：主屏幕安装、图标生成与真机验收。
- [发布流程](docs/release.md)：Android APK 与容器镜像的版本约定、发布步骤和安全要求。
- [生产部署](deploy/closed/README.md)：systemd + nginx 安装与验证。
- [Podman 打包](deploy/podman/README.md)：GHCR 发布规则、本地构建与容器启动方式。

## 参与贡献

参与贡献前请先阅读[贡献指南](CONTRIBUTING.md)，了解环境要求、提交规范与分支约定。日常开发用 `just check-server` 或 `just lint-web` 检查当前模块，提交前运行 `just ci`。发现安全问题请按[安全说明](https://github.com/open-ncut/.github/blob/main/SECURITY.md)私下上报，不要发公开 Issue。
