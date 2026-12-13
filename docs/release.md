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
```
