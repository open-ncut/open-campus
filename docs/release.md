# 发布流程

本文约定 Open Campus 的版本标签，以及 Android APK 与容器镜像的发布方式。发布前请先完成文末的“发布前检查”。

## 版本与标签约定

- **Android**：Git 标签使用 `android-vX.Y.Z`。仓库已有 `android-v1.139.0`、`android-v1.139.1`、`android-v1.139.2`。
- **容器镜像**：正式版本使用 `vX.Y.Z` Git 标签。`container.yml` 还会自动发布 `main`、`latest`、`staging` 和 `sha-<完整提交 SHA>` 等标签，详见下文。

标签只用于已经通过检查的提交，不要在发布后移动或复用标签。

## Android 发布流程

Android 发布目前是手动流程，仓库中没有自动签名或自动创建 Release 的流水线。

1. 在 GitHub Actions 中手动运行 **Open Campus Android APK**（`.github/workflows/android-apk.yml`），选择：
   - `ref`：要构建的分支、标签或完整提交 SHA；留空时使用触发运行时的 `github.sha`。
   - `archs`：目标 Android ABI，默认 `arm64-v8a`。只有需要支持 32 位设备或模拟器时才增加其他 ABI。
2. 流水线产出未签名 APK，上传为 artifact `open-campus-android-unsigned`，保留 7 天。同次运行还会上传保留 7 天的 `gradle-profile`。
3. 下载 `app-release-unsigned.apk`，在本地或受控环境使用 Open Campus 发布证书签名：

   ```sh
   apksigner sign --ks /path/to/open-campus-release.keystore \
     --out open-campus-X.Y.Z.apk app-release-unsigned.apk
   ```

4. 验证签名，并记录证书指纹：

   ```sh
   apksigner verify --print-certs open-campus-X.Y.Z.apk
   ```

5. 生成校验和：

   ```sh
   sha256sum open-campus-X.Y.Z.apk > SHA256SUMS
   ```

6. 创建 `android-vX.Y.Z` 标签与 GitHub Release，附上签名后的 APK 和 `SHA256SUMS`。Release 正文至少写明版本号、目标 ABI、对应提交 SHA 和证书 SHA-256 指纹。

签名密钥和 keystore 不要放进仓库，也不要上传到 Release。后续若改为自动化，应把签名材料放到受保护的 GitHub Environment / Secrets 中，而不是提交到仓库。

## 容器发布流程

`.github/workflows/container.yml` 在以下情况运行：

- 推送到 `main`、`staging` 或 `v*` 标签时构建、冒烟测试并发布镜像；只改文档的提交会被 `paths-ignore` 跳过。
- Pull Request 只构建并冒烟测试，不发布。
- 手动 `workflow_dispatch` 时可选择构建平台。

流水线通过 `scripts/build-images.sh` 构建三个组件，再用 `scripts/smoke-images.sh` 分别验证 API、网关和推送中继：

- `ghcr.io/open-ncut/open-campus-server`
- `ghcr.io/open-ncut/open-campus-edge`
- `ghcr.io/open-ncut/open-campus-push-relay`

默认构建 `linux/amd64`。需要双架构时，在 Actions 中手动运行流水线，将平台选择为 `linux/amd64,linux/arm64`；两种架构会分别构建并发布为同一个 OCI manifest。推送标签规则与 [Podman 打包说明](../deploy/podman/README.md)一致：

| 触发 | GHCR 标签 |
| --- | --- |
| `main` | `main`、`latest`、`sha-<完整提交 SHA>` |
| `staging` | `staging`、`staging-sha-<完整提交 SHA>` |
| `v*` Git 标签 | 版本名（即 `vX.Y.Z`）、`sha-<完整提交 SHA>` |
| Pull Request | 不发布，只构建并验证 |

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
