# 发布流程

所有发布均采用**本地增量构建**（服务端直传部署，Android 离线签名），不使用 GitHub Actions。发布前须确保 `just ci`（或 `pre-push` 门禁）通过。

## 1. 服务端预发与生产上线

在顶层工作区根目录（`open-ncut/`）执行：

```bash
# 1) 部署预发并跑完 7 项隔离/健康/测试账号自动验收
just staging
just staging-login --invite   # 查看网页 Basic Auth 密码并签发测试邀请码，人工复核 https://staging.open.oak.md

# 2) 合并到 main 并推送（自动触发本地增量 pre-push 检查）
git -C open-campus push

# 3) 秒级发布到生产
just deploy                   # 同时发布 API + Web（加 --with-sync 含同步器）
```

也可按组件单独发布：`just deploy-server`、`just deploy-web`（改了 `nginx.conf` 加 `--rebuild-image`）、`just deploy-sync`。正式里程碑打 `vX.Y.Z` 标签。

## 2. Android APK 离线签名发布

Android 标签格式为 `android-vX.Y.Z`（如 `android-v1.139.2`）。本地构建环境需 JDK 17、Android SDK 37、NDK `27.1.12297006`、CMake `3.30.5`：

```bash
# 1) 打标签并推送
git tag android-vX.Y.Z && git push origin android-vX.Y.Z

# 2) 本地增量构建未签名 APK 并创建 GitHub draft Release（默认 arm64-v8a；需 32 位加 --archs arm64-v8a,armeabi-v7a）
just android-apk --draft-release android-vX.Y.Z

# 3) 使用离线保存的专用 keystore 签名并校验（切勿将 keystore 放入仓库或上传）
apksigner sign --ks /path/to/open-campus-release.keystore \
  --out Open-Campus-Android-X.Y.Z.apk \
  target/android/Open-Campus-Android-X.Y.Z-unsigned.apk
apksigner verify --print-certs Open-Campus-Android-X.Y.Z.apk

# 4) 上传签名包与校验和，删除 unsigned 临时附件并正式公开 Release
sha256sum Open-Campus-Android-X.Y.Z.apk > SHA256SUMS
gh release upload android-vX.Y.Z Open-Campus-Android-X.Y.Z.apk SHA256SUMS --clobber
gh release delete-asset android-vX.Y.Z Open-Campus-Android-X.Y.Z-unsigned.apk --yes
gh release edit android-vX.Y.Z --draft=false

# 5) 将完全同一份已签名 APK 发布到自建 F-Droid 源（https://fdroid.open.oak.md/repo）
#    首次使用前需先运行一次 `just fdroid-init` 并配置 DNS（fdroid.open.oak.md -> 服务器 IP）
just fdroid-publish Open-Campus-Android-X.Y.Z.apk
```

> 说明：F-Droid 客户端严格以 APK 的 `versionCode` 判断更新，每次发版请确保 `versionCode` 严格递增；自建 F-Droid 仓库索引签名密钥离线保存在 `~/.secrets/open-campus/fdroid/`，切勿入库或丢失。查看指纹与一键加源链接可运行 `just fdroid-info`。

## 3. Android 自建 OTA 热更新（Expo Updates v1）

纯 JS/TS/UI 改动无需重打 APK，直接通过自建 OTA 端点（`https://<域名>/updates/manifest`）推送给对应原生壳包（`runtimeVersion` 默认为 `oc-1`，仅在原生依赖/SDK 变化时递增为 `oc-2`）。

### 3.1 首次初始化签名密钥（只需执行一次）

```bash
# 生成 RSA-2048 私钥（~/.secrets/open-campus/ota-private-key.pem，离线妥善保管）
# 以及内置到 APK 的公钥证书（open-campus/social-app/code-signing/open-campus-certificate.pem）
just ota-keygen
```

生成公钥证书并提交后，用 `just android-apk` 重新打包并签名一次带证书的 `oc-1` 基础壳包（上传到自建 F-Droid 仓库或 GitHub Release）。

### 3.2 日常秒级推送与回滚

```bash
# 1) 推到预发通道验证（staging.open.oak.md）
just deploy-ota --staging

# 2) 推到生产（零重启、自动验签并校验 /updates/manifest）
just deploy-ota

# 3) 查看历史快照 / 秒级回滚
just ota-list
just rollback-ota                # 回滚到上一个版本
just rollback-ota <release-id>   # 回滚到指定快照
```

> 说明：若仅更新了服务端 API 与 Web，先执行 `just deploy`（首次上线 OTA 路由时因 `nginx.conf` 变更，`deploy-web` 会自动重建 edge 镜像），再执行 `just deploy-ota`。
> 若升级了原生模块或 React Native/Expo SDK，将 `OPEN_CAMPUS_RUNTIME_VERSION` 递增为 `oc-2` 并新发一次壳包。
