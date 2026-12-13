#!/usr/bin/env bash
# 本地构建 Open Campus 未签名 Android Release APK（可选直接上传为 GitHub draft Release）。
# 复用本机 ~/.cache/ccache、~/.gradle、pnpm store 与 .cache/android-release 增量产物。
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
OPEN_CAMPUS_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd)"

REF="HEAD"
ARCHS="${OPEN_CAMPUS_ANDROID_ARCHS:-arm64-v8a}"
DRAFT_TAG=""
CLEAN=0

usage() {
  cat <<'EOF'
Usage: scripts/android-release/build-local.sh [options]

Options:
  --archs <abis>            Android ABIs to build (default: arm64-v8a; full: armeabi-v7a,arm64-v8a,x86,x86_64)
  --ref <git-ref>           Git ref in open-campus to archive social-app from (default: HEAD)
  --draft-release <tag>     Create/update GitHub draft Release for android-vX.Y.Z via gh CLI
  --clean                   Wipe .cache/android-release before building
  -h, --help                Show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --archs)
      ARCHS="${2:?missing value for --archs}"
      shift 2
      ;;
    --ref)
      REF="${2:?missing value for --ref}"
      shift 2
      ;;
    --draft-release)
      DRAFT_TAG="${2:?missing tag (e.g. android-v1.140.0) for --draft-release}"
      if [[ "$DRAFT_TAG" != android-v* ]]; then
        echo "error: --draft-release 标签必须以 android-v 开头（收到：$DRAFT_TAG）" >&2
        exit 2
      fi
      if [ "$REF" = "HEAD" ] && git -C "$OPEN_CAMPUS_ROOT" rev-parse -q --verify "refs/tags/$DRAFT_TAG" >/dev/null 2>&1; then
        REF="$DRAFT_TAG"
      fi
      shift 2
      ;;
    --clean)
      CLEAN=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

t_start="$(date +%s)"

# 1. Android SDK 自动探测
if [ -z "${ANDROID_HOME:-}" ] && [ -n "${ANDROID_SDK_ROOT:-}" ]; then
  export ANDROID_HOME="$ANDROID_SDK_ROOT"
elif [ -z "${ANDROID_HOME:-}" ] && [ -d "$HOME/Android/Sdk" ]; then
  export ANDROID_HOME="$HOME/Android/Sdk"
fi
if [ -z "${ANDROID_HOME:-}" ] || [ ! -d "$ANDROID_HOME" ]; then
  echo "error: 未找到 Android SDK（请设置 ANDROID_HOME 或安装到 ~/Android/Sdk）" >&2
  exit 1
fi
export ANDROID_SDK_ROOT="$ANDROID_HOME"

# 2. JDK 探测（优先使用 ANDROID_JAVA_HOME 或本机已安装的完整 JDK 17 / 21）
if [ -n "${ANDROID_JAVA_HOME:-}" ]; then
  export JAVA_HOME="$ANDROID_JAVA_HOME"
else
  for candidate in \
    "$HOME"/.sdkman/candidates/java/17* \
    "$HOME"/.sdkman/candidates/java/21* \
    /usr/lib/jvm/java-17-openjdk* \
    /usr/lib/jvm/java-21-openjdk*; do
    if [ -x "$candidate/bin/javac" ]; then
      export JAVA_HOME="$candidate"
      break
    fi
  done
fi
if [ -n "${JAVA_HOME:-}" ] && [ -x "$JAVA_HOME/bin/java" ]; then
  export PATH="$JAVA_HOME/bin:$PATH"
fi

if ! command -v javac >/dev/null 2>&1; then
  echo "error: 未找到 javac（仅安装了 JRE），请安装 JDK 17（如 sdk install java 17.0.18-tem）" >&2
  exit 1
fi
java_major="$(java -version 2>&1 | head -n1 | sed -E 's/.*"([0-9]+).*/\1/')"
if [[ "$java_major" =~ ^[0-9]+$ ]] && [ "$java_major" -gt 25 ]; then
  echo "error: 当前 JDK 版本为 $java_major，Gradle Groovy 编译不支持 >25；请安装 JDK 17（无需切换全局默认：sdk install java 17.0.18-tem）或指定 ANDROID_JAVA_HOME" >&2
  exit 1
fi

# 2.5 按需一次性补齐 Android cmdline-tools 与 Hermes/RN 所需的 SDK CMake
SDKMANAGER="$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager"
if [ ! -x "$SDKMANAGER" ]; then
  echo "==> Bootstrapping Android SDK cmdline-tools into $ANDROID_HOME/cmdline-tools/latest"
  cmdline_tmp="$(mktemp -d)"
  curl --fail --silent --show-error --location --retry 3 \
    https://dl.google.com/android/repository/commandlinetools-linux-13114758_latest.zip \
    --output "$cmdline_tmp/cmdline-tools.zip"
  printf '%s  %s\n' '7ec965280a073311c339e571cd5de778b9975026cfcbe79f2b1cdcb1e15317ee' "$cmdline_tmp/cmdline-tools.zip" | sha256sum --check
  mkdir -p "$ANDROID_HOME/cmdline-tools"
  unzip -q "$cmdline_tmp/cmdline-tools.zip" -d "$cmdline_tmp"
  rm -rf "$ANDROID_HOME/cmdline-tools/latest"
  mv "$cmdline_tmp/cmdline-tools" "$ANDROID_HOME/cmdline-tools/latest"
  rm -rf "$cmdline_tmp"
fi
if [ ! -d "$ANDROID_HOME/cmake/3.22.1" ] || [ ! -d "$ANDROID_HOME/cmake/3.30.5" ]; then
  echo "==> Installing Android SDK CMake (3.22.1 & 3.30.5)"
  (yes || true) | "$SDKMANAGER" --sdk_root="$ANDROID_HOME" --licenses >/dev/null
  "$SDKMANAGER" --sdk_root="$ANDROID_HOME" --install 'cmake;3.22.1' 'cmake;3.30.5'
fi

# 3. 启用 ccache（若本机已安装）
if command -v ccache >/dev/null 2>&1; then
  mkdir -p "${CCACHE_DIR:-$HOME/.cache/ccache}" 2>/dev/null || true
  [ -w "${CCACHE_DIR:-$HOME/.cache/ccache}" ] || export CCACHE_DIR="${TMPDIR:-/tmp}/open-campus-ccache"
  export CCACHE_COMPILERCHECK=content
  export CCACHE_SLOPPINESS=pch_defines,time_macros
  export CCACHE_COMPRESS=true
  export CMAKE_C_COMPILER_LAUNCHER=ccache
  export CMAKE_CXX_COMPILER_LAUNCHER=ccache
fi

export OPEN_CAMPUS_ANDROID_ARCHS="$ARCHS"
COMMIT_SHA="$(git -C "$OPEN_CAMPUS_ROOT" rev-parse "${REF}^{commit}")"
SHORT_SHA="${COMMIT_SHA:0:7}"

WORK_ROOT="$OPEN_CAMPUS_ROOT/.cache/android-release"
APP_DIR="$WORK_ROOT/social-app"
SRC_TMP="$(mktemp -d)"
trap 'rm -rf -- "$SRC_TMP"' EXIT

if [ "$CLEAN" -eq 1 ]; then
  echo "==> Cleaning $WORK_ROOT"
  rm -rf "$WORK_ROOT"
fi
mkdir -p "$APP_DIR"

echo "==> [1/4] Syncing clean social-app snapshot ($REF @ $SHORT_SHA) into $APP_DIR"
git -C "$OPEN_CAMPUS_ROOT" archive "${COMMIT_SHA}:social-app" | tar -xC "$SRC_TMP"
rsync -rlpc --delete \
  --exclude='/node_modules' \
  --exclude='/android' \
  "$SRC_TMP/" "$APP_DIR/"

echo "==> [2/4] Installing dependencies & preparing Open Campus native project (ARCHS=$ARCHS, JAVA_HOME=${JAVA_HOME:-system})"
cd "$APP_DIR"
lock_hash="$(sha256sum pnpm-lock.yaml | awk '{print $1}')"
if [ ! -d node_modules/.pnpm ] || [ "$(cat "$WORK_ROOT/pnpm-lock.sha256" 2>/dev/null || true)" != "$lock_hash" ]; then
  pnpm install --frozen-lockfile --prefer-offline
  printf '%s\n' "$lock_hash" > "$WORK_ROOT/pnpm-lock.sha256"
fi
pnpm lexicons:generate
pnpm intl:compile
OPEN_CAMPUS_ASSET_CACHE="$WORK_ROOT/asset-cache" \
OPEN_CAMPUS_INCREMENTAL_PREBUILD=1 \
  "$SCRIPT_DIR/prepare-native.sh" "$APP_DIR"
pnpm typecheck:android

cd "$APP_DIR/android"
if grep -q '^reactNativeArchitectures=' gradle.properties; then
  sed -i "s/^reactNativeArchitectures=.*/reactNativeArchitectures=$ARCHS/" gradle.properties
else
  printf '\nreactNativeArchitectures=%s\n' "$ARCHS" >> gradle.properties
fi
mem_kb="$(awk '/^MemTotal:/ {print $2}' /proc/meminfo 2>/dev/null || echo 0)"
if [ "$mem_kb" -ge 24000000 ] && grep -q '^org\.gradle\.jvmargs=-Xmx4096m' gradle.properties; then
  sed -i 's/^org\.gradle\.jvmargs=.*/org.gradle.jvmargs=-Xmx12g -XX:MaxMetaspaceSize=2048m/' gradle.properties
fi

echo "==> [3/4] Assembling unsigned release APK (workers=$(nproc))"
(
  cd "$APP_DIR"
  source ./.env.android-release
  export EXPO_NO_TELEMETRY=1
  cd android
  ./gradlew :app:assembleRelease \
    -PreactNativeArchitectures="$ARCHS" \
    --console=plain \
    --max-workers="$(nproc)" \
    --parallel \
    --build-cache \
    --configure-on-demand
)

UNSIGNED_SRC="$APP_DIR/android/app/build/outputs/apk/release/app-release-unsigned.apk"
if [ ! -f "$UNSIGNED_SRC" ]; then
  echo "error: APK 未生成：$UNSIGNED_SRC" >&2
  exit 1
fi

OUT_DIR="$OPEN_CAMPUS_ROOT/target/android"
mkdir -p "$OUT_DIR"
if [ -n "$DRAFT_TAG" ]; then
  VERSION="${DRAFT_TAG#android-v}"
else
  VERSION="$SHORT_SHA"
fi
APK_NAME="Open-Campus-Android-${VERSION}-unsigned.apk"
OUT_APK="$OUT_DIR/$APK_NAME"
cp -f "$UNSIGNED_SRC" "$OUT_APK"
(cd "$OUT_DIR" && sha256sum "$APK_NAME" > SHA256SUMS)

echo "==> [4/4] Artifact ready in $(( $(date +%s) - t_start ))s:"
echo "    APK:        $OUT_APK"
echo "    SHA256SUMS: $OUT_DIR/SHA256SUMS"
cat "$OUT_DIR/SHA256SUMS"

if [ -n "$DRAFT_TAG" ]; then
  echo "==> Uploading unsigned APK to GitHub draft Release $DRAFT_TAG"
  REPO="${OPEN_CAMPUS_GH_REPO:-open-ncut/open-campus}"
  NOTES_FILE="$SRC_TMP/release-notes.md"
  cat > "$NOTES_FILE" <<EOF
未签名构建：这是 Open Campus Android ${VERSION}（提交 \`${SHORT_SHA}\`，ABI \`${ARCHS}\`）的 unsigned APK，不能直接分发给用户。

发布前必须使用 Open Campus 发布证书签名，并用签名后的 APK 替换本 Release 中的 unsigned 附件，确认无误后才能把 draft 发布为正式版本。

当前附件：
- ${APK_NAME}（未签名，待替换）
- SHA256SUMS（上述文件的 SHA-256 校验和）

签名与校验步骤见 docs/release.md。
EOF

  if gh release view "$DRAFT_TAG" --repo "$REPO" >/dev/null 2>&1; then
    is_draft="$(gh release view "$DRAFT_TAG" --repo "$REPO" --json isDraft --jq .isDraft)"
    if [ "$is_draft" != "true" ]; then
      echo "error: Release $DRAFT_TAG 已正式发布，拒绝覆盖已签名附件" >&2
      exit 1
    fi
    gh release upload "$DRAFT_TAG" --repo "$REPO" "$OUT_APK" "$OUT_DIR/SHA256SUMS" --clobber
  else
    gh release create "$DRAFT_TAG" \
      --repo "$REPO" \
      --target "$COMMIT_SHA" \
      --draft \
      --title "Open Campus Android ${VERSION}" \
      --notes-file "$NOTES_FILE" \
      "$OUT_APK" "$OUT_DIR/SHA256SUMS"
  fi
  echo "==> Draft Release $DRAFT_TAG updated"
fi
