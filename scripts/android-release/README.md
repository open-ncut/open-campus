# Open Campus Android

安装客户端依赖后，使用本目录的脚本为 Android 准备独立的源码副本。脚本使用 Phosphor Icons 和 Open Doodles，并按固定版本和校验和下载素材。许可证随 APK 打包。应用包名为 `md.oak.opencampus`，连接 `https://open.oak.md`。

在递归克隆的仓库根目录运行以下命令。需要 Node 24、pnpm 12.16.1、JDK 17、Android 平台 37.0、Build Tools 37.0.0、NDK 27.1.12297006 和 CMake 3.30.5。

```sh
repo_dir="$PWD"
app_dir="$(mktemp -d)"
git -C social-app archive HEAD | tar -x -C "$app_dir"
cd "$app_dir"
pnpm install --frozen-lockfile
"$repo_dir/scripts/android-release/prepare-native.sh" "$app_dir"
. ./.env.android-release
pnpm typecheck:android
cd android
./gradlew :app:assembleRelease
```

未签名 APK 位于 `app/build/outputs/apk/release/`。使用该应用的发布密钥签名后，运行 Android SDK 的 `apksigner verify` 检查签名。

- [Phosphor Icons 的 MIT 许可证](https://github.com/phosphor-icons/core/blob/main/LICENSE)
- [Open Doodles 的 CC0 许可说明](https://www.opendoodles.com/about)
