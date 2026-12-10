# 发布流程

本文约定 Open Campus 的版本标签，以及 Android APK 与容器镜像的发布方式。发布前请先完成文末的“发布前检查”。

## 版本与标签约定

- **Android**：Git 标签使用 `android-vX.Y.Z`。仓库已有 `android-v1.139.0`、`android-v1.139.1`、`android-v1.139.2`。
- **容器镜像**：正式版本使用 `vX.Y.Z` Git 标签。`container.yml` 仅支持手动触发，按所选分支或标签发布 `main`、`latest`、`staging` 和 `sha-<完整提交 SHA>` 等标签，详见下文。

标签只用于已经通过检查的提交，不要在发布后移动或复用标签。

## Android 发布流程

Android 采用“自动构建 draft、手动签名发布”的方式：

- 推送 `android-vX.Y.Z` 标签会触发 `.github/workflows/android-apk.yml`，自动构建**未签名** APK，并为该标签创建 **draft** GitHub Release，附上 unsigned APK 和 `SHA256SUMS`。
- 也可以手动运行该 workflow（`workflow_dispatch`），此时只构建并上传 artifact，不会创建 Release。
- 签名仍是手动步骤，自动发布未启用：维护者需要下载 APK、签名、验证、替换 Release 附件，然后才手动发布 draft。

1. 触发构建，二选一：
   - 推送 `android-vX.Y.Z` 标签，自动使用默认 ABI `arm64-v8a`：

     ```sh
     git tag android-vX.Y.Z
     git push origin android-vX.Y.Z
     ```

   - 在 GitHub Actions 中手动运行 **Open Campus Android APK**（`.github/workflows/android-apk.yml`），选择：
     - `ref`：要构建的分支、标签或完整提交 SHA；留空时使用触发运行时的 `github.sha`。
     - `archs`：目标 Android ABI，默认 `arm64-v8a`。只有需要支持 32 位设备或模拟器时才增加其他 ABI。
2. 流水线产出未签名 APK，上传为 artifact `open-campus-android-unsigned`，保留 7 天。同次运行还会上传保留 7 天的 `gradle-profile`。标签触发时还会自动创建名为 `android-vX.Y.Z` 的 draft Release，资产为 `Open-Campus-Android-X.Y.Z-unsigned.apk` 和 `SHA256SUMS`。
3. 下载 unsigned APK（artifact 或 draft Release 附件），在本地或受控环境使用 Open Campus 发布证书签名：

   ```sh
   apksigner sign --ks /path/to/open-campus-release.keystore \
     --out Open-Campus-Android-X.Y.Z.apk Open-Campus-Android-X.Y.Z-unsigned.apk
   ```

4. 验证签名，并记录证书指纹：

   ```sh
   apksigner verify --print-certs Open-Campus-Android-X.Y.Z.apk
   ```

5. 重新生成签名后 APK 的校验和，上传签名后的 APK 和新的 `SHA256SUMS`（`--clobber` 只覆盖同名文件，不会删除旧的 unsigned 附件）：

   ```sh
   sha256sum Open-Campus-Android-X.Y.Z.apk > SHA256SUMS
   gh release upload android-vX.Y.Z \
     Open-Campus-Android-X.Y.Z.apk SHA256SUMS --clobber
   ```

6. 删除 draft Release 里的 unsigned 附件：

   ```sh
   gh release delete-asset android-vX.Y.Z \
     Open-Campus-Android-X.Y.Z-unsigned.apk --yes
   ```

7. 检查 draft Release 正文，补全版本号、目标 ABI、对应提交 SHA 和证书 SHA-256 指纹，然后手动发布：

   ```sh
   gh release edit android-vX.Y.Z --draft=false
   ```

   也可以直接在 GitHub 页面编辑并发布。发布前必须确认 unsigned 附件已被删除，附件中只保留签名后的 APK 和对应的 `SHA256SUMS`。

签名密钥和 keystore 不要放进仓库，也不要上传到 Release。自动发布未启用；将来若改为自动化，应把签名材料放到受保护的 GitHub Environment / Secrets 中，并增加人工审批，而不是提交到仓库。

## 容器发布流程

`.github/workflows/container.yml` 仅通过 GitHub Actions 手动触发（`workflow_dispatch`）运行：

- 触发时可选择目标分支/标签和构建平台（默认 `linux/amd64`，可选 `linux/amd64,linux/arm64`）。
- 在 `main`、`staging` 或 `v*` 标签上触发时，构建、冒烟测试并发布镜像到 GHCR。
- 在其他分支上触发时，只构建并冒烟测试，不发布镜像。

流水线通过 `scripts/build-images.sh` 构建三个组件，再用 `scripts/smoke-images.sh` 分别验证 API、网关和推送中继：

- `ghcr.io/open-ncut/open-campus-server`
- `ghcr.io/open-ncut/open-campus-edge`
- `ghcr.io/open-ncut/open-campus-push-relay`

默认构建 `linux/amd64`。需要双架构时，在 Actions 中手动运行流水线，将平台选择为 `linux/amd64,linux/arm64`；两种架构会分别构建并发布为同一个 OCI manifest。推送标签规则与 [Podman 打包说明](../deploy/podman/README.md)一致：

| 触发分支 / 标签 | GHCR 标签 |
| --- | --- |
| `main` | `main`、`latest`、`sha-<完整提交 SHA>` |
| `staging` | `staging`、`staging-sha-<完整提交 SHA>` |
| `v*` Git 标签 | 版本名（即 `vX.Y.Z`）、`sha-<完整提交 SHA>` |
| 其他分支 | 不发布，只构建并验证 |

Web 构建使用的公共地址和域名来自仓库 Actions Variables：`main` 与版本标签使用 `OPEN_CAMPUS_PUBLIC_URL`、`OPEN_CAMPUS_DOMAIN`；`staging` 使用 `OPEN_CAMPUS_STAGING_PUBLIC_URL`、`OPEN_CAMPUS_STAGING_DOMAIN`。需要公开联系邮箱时设置 `EXPO_PUBLIC_OPEN_CAMPUS_SUPPORT_EMAIL`。具体缺省值和部署方式见 [Podman 打包说明](../deploy/podman/README.md)。

本地构建与冒烟测试：

```sh
git submodule update --init --recursive
just podman-build
just podman-smoke
```

`container.yml` 目前没有 cosign 签名、SBOM 或 provenance 证明，这些是后续需要补齐的供应链安全项。

## 发布前检查

- CI 全绿：确认 `ci.yml` 的必需检查均已通过，包括后端测试、封闭部署边界检查和前端 Lint / Typecheck / 测试 / Web 导出。
- 确认 `main` 分支 ruleset 中配置的必需检查已经满足；合并队列（merge queue）中的提交也要通过同样的检查。
- 不要绕过标签保护。`android-v*`、`v*` 等发布标签应只指向经过验证的提交，发布后不改写。
- 不要提交密钥：keystore、签名密码、部署密钥、推送提供商密钥和任何 token 都不能进入仓库、提交信息、构建日志或 Release 附件。
- 检查容器构建所需的 Actions Variables 已按目标渠道配置，避免把 staging 地址打进 `main` 或版本镜像。
- 确认发布说明包含版本、ABI（Android）、提交 SHA 和校验和，便于使用者验证产物。

## 安全要求

- Android 签名使用专用的 Open Campus 发布证书，私钥只保存在受控的离线或受保护环境中。
- 容器发布使用 GitHub Actions 的 `GITHUB_TOKEN` 登录 GHCR；不要额外创建长期有效的个人 token 写入工作流。
- 后续自动化签名时，应使用 GitHub 受保护的 Environment 与 Secrets，并为发布流程增加人工审批。
- 若密钥泄露，立即停止发布、吊销相关凭证并更换密钥，同时评估已发布产物是否需要撤回。
