# Open Campus 单仓命令入口（运行 `just` 查看核心命令；首次使用直接 `just dev`）

set shell := ["bash", "-euo", "pipefail", "-c"]

web_env := "./scripts/web-env.sh"
workspace_manifest := "Cargo.toml"
sync_config := "sources.toml"
sync := "cargo run --quiet --manifest-path " + workspace_manifest + " -p campus-sync -- --config " + sync_config + " --db server/data/open-campus.db --blob-dir server/data/blobs"

[private]
default:
    @echo "Open Campus 开发命令（启动：just dev｜快检：just quick｜全量门禁：just ci）"
    @echo
    @just --list --unsorted

# 安装前端依赖、编译多语言、挂载 pre-push 门禁并初始化 sources.toml
[group('1. 开发与运行')]
setup:
    {{ web_env }} pnpm install --frozen-lockfile
    @just _ensure-locales
    @just hooks
    @if [ ! -f "{{ sync_config }}" ]; then \
        {{ sync }} init; \
    fi

# 启动全栈开发环境（后端 :3000 + Web :8081，首次自动执行 setup）
[group('1. 开发与运行')]
dev: _ensure-deps
    ./scripts/dev.sh

# 只启动 Rust 后端（http://localhost:3000）
[group('1. 开发与运行')]
server:
    cd server && cargo run -p open-campus-server

# 只启动 Web 前端（http://localhost:8081）
[group('1. 开发与运行')]
[positional-arguments]
web *args: _ensure-deps
    ./scripts/expo-web.sh "$@"

# 运行 Android 开发客户端（自动命中本地 APK 缓存）
[group('1. 开发与运行')]
android *args: _ensure-deps
    {{ web_env }} pnpm android {{ args }}

# 同步一次校园动态与本地媒体（如：just sync --pages 1）
[group('2. 数据与后台')]
sync *args: _ensure-sync
    {{ sync }} sync {{ args }}

# 查看高校源与启用状态（启停用 just enable / just disable <key>）
[group('2. 数据与后台')]
schools: _ensure-sync
    {{ sync }} config list

# 签发/查询/撤销邀请码（如：just invite issue --count 1 --note "dev"）
[group('2. 数据与后台')]
[positional-arguments]
invite *args:
    ./scripts/invites.sh "$@"

# 管理网页后台管理员（如：just admin add <did> / just admin list）
[group('2. 数据与后台')]
[positional-arguments]
admin *args:
    ./scripts/admin.sh "$@"

# 管理可信认证者名单（如：just verifier list）
[group('2. 数据与后台')]
[positional-arguments]
verifier *args:
    ./scripts/trusted-verifier.sh "$@"

# 按模块秒级自检（默认 server；可选 web、rust、campus-core、campus-sync、dlxy-reader、xym-reader、push-relay）
[group('3. 检查与测试')]
[positional-arguments]
quick target="server":
    @case "$1" in \
        server) just check-server ;; \
        rust) just check-rust ;; \
        web) just lint-web ;; \
        campus-core|campus-sync|dlxy-reader|xym-reader) cargo clippy --manifest-path "{{ workspace_manifest }}" -p "$1" --all-targets -- -D warnings ;; \
        push-relay) (cd push-relay && go vet ./... && go test ./...) ;; \
        *) echo "未知模块 $1，可选 server、rust、web、campus-core、campus-sync、dlxy-reader、xym-reader、push-relay" >&2; exit 2 ;; \
    esac

# 全仓静态检查（封闭策略、部署边界、Rust 格式/Clippy、前端 Lint/TS）
[group('3. 检查与测试')]
check: _ensure-deps
    ./scripts/check-closed-web.sh
    ./scripts/check-brand-links.sh
    ./scripts/check-frontend-conventions.sh
    ./scripts/check-intl-catalog.sh
    just check-rust
    ./deploy/closed/verify.sh
    just lint-web

# 运行全仓 Rust 单测与前端核心单测（定向用 just test-server / just test-web）
[group('3. 检查与测试')]
test: test-rust test-web

# 一键执行全部本地 CI 门禁（check + test + 隔离冒烟测试）
[group('3. 检查与测试')]
ci: check test smoke-isolated

# 全栈 E2E 测试（可加 --with-dlxy --with-xym）
[group('3. 检查与测试')]
e2e *args: _ensure-deps
    python3 scripts/e2e.py {{ args }}

# 构建生产部署全套产物（Release 二进制 + Web 静态包 + 部署边界校验）
[group('4. 构建与打包')]
release: _ensure-deps
    cargo build --release --manifest-path "{{ workspace_manifest }}" --workspace
    just build-web
    ./deploy/closed/verify.sh

# 本地增量打包未签名 Android Release APK（可选 --archs / --draft-release android-vX.Y.Z）
[group('4. 构建与打包')]
[positional-arguments]
android-apk *args:
    ./scripts/android-release/build-local.sh "$@"

# 离线生成 Open Campus 专用 OTA 代码签名密钥对
[group('4. 构建与打包')]
[positional-arguments]
ota-keygen *args:
    ./scripts/ota/generate-keys.sh "$@"

# 本地导出并签名 Android OTA 更新包（Expo Updates v1）
[group('4. 构建与打包')]
[positional-arguments]
build-ota *args:
    ./scripts/ota/build-ota.sh "$@"

# 用 Podman 打包全套容器镜像（验证用 just podman-smoke）
[group('4. 构建与打包')]
[positional-arguments]
podman-build tag="local":
    bash scripts/build-images.sh "$1"

# 清理构建产物（保留 server/data 本地数据库与 Blob）
[group('4. 构建与打包')]
clean:
    cargo clean --manifest-path "{{ workspace_manifest }}"
    rm -rf social-app/dist social-app/bskyweb/static/_expo social-app/bskyweb/static/assets
    rm -f social-app/bskyweb/templates/scripts.html social-app/bskyweb/templates/fonts.html

# --- 以下内部/细分命令保持全部脚本与习惯兼容，隐藏出默认菜单 ---

[private]
hooks:
    @if [ -d .git/hooks ]; then \
        ln -sf ../../scripts/pre-commit.sh .git/hooks/pre-commit; \
        ln -sf ../../scripts/pre-push.sh .git/hooks/pre-push; \
        echo "已安装本地门禁 -> .git/hooks/pre-commit, .git/hooks/pre-push"; \
    fi

[private]
android-start *args: _ensure-deps
    {{ web_env }} expo start --dev-client {{ args }}

[private]
android-prod *args: _ensure-deps
    {{ web_env }} pnpm android:prod {{ args }}

[private]
android-prebuild *args: _ensure-deps
    {{ web_env }} pnpm prebuild:incremental --platform android {{ args }}

[private]
android-prebuild-pch *args: _ensure-deps
    EXPO_USE_ANDROID_PRECOMPILED_HEADERS=1 {{ web_env }} pnpm prebuild:incremental --platform android {{ args }}

[private]
android-cache-clear:
    rm -rf social-app/.expo/build-cache .cache/android-release

[private]
watch *args: _ensure-sync
    {{ sync }} daemon {{ args }}

[private]
status *args: _ensure-sync
    {{ sync }} status {{ args }}

[private]
enable +keys: _ensure-sync
    {{ sync }} config enable {{ keys }}

[private]
disable +keys: _ensure-sync
    {{ sync }} config disable {{ keys }}

[private]
[positional-arguments]
repair-post-text *args: _ensure-sync
    {{ sync }} repair-post-text "$@"

[private]
verify *args: _ensure-sync
    {{ sync }} verify {{ args }}

[private]
sync-backfill *args: _ensure-sync
    {{ sync }} backfill-media {{ args }}

[private]
audit *args: _ensure-sync
    {{ sync }} audit {{ args }}

[private]
media-failures *args: _ensure-sync
    {{ sync }} media-failures {{ args }}

[private]
backup output="server/data/backup.jsonl" *args: _ensure-sync
    {{ sync }} export --output "{{ output }}" {{ args }}

[private]
check-rust:
    ./scripts/check-closed-server.sh
    cargo fmt --manifest-path "{{ workspace_manifest }}" --all -- --check
    cargo clippy --manifest-path "{{ workspace_manifest }}" --workspace --all-targets -- -D warnings

[private]
check-server:
    ./scripts/check-closed-server.sh
    cargo fmt --manifest-path "{{ workspace_manifest }}" -p open-campus-server -- --check
    cargo clippy --manifest-path "{{ workspace_manifest }}" -p open-campus-server --all-targets -- -D warnings

[private]
lint-web: _ensure-deps
    {{ web_env }} oxlint --quiet src modules
    {{ web_env }} node scripts/check-sentry-browser-version.mjs
    {{ web_env }} tsc --project ./tsconfig.check.web.json --incremental --tsBuildInfoFile node_modules/.cache/open-campus-web.tsbuildinfo

[private]
verify-deploy:
    ./deploy/closed/verify.sh

[private]
fmt:
    cargo fmt --manifest-path "{{ workspace_manifest }}" --all

[private]
test-rust:
    cargo test --manifest-path "{{ workspace_manifest }}" --workspace
    cargo test --manifest-path "{{ workspace_manifest }}" --doc --workspace

[private]
[positional-arguments]
test-server *args:
    cargo test --manifest-path "{{ workspace_manifest }}" -p open-campus-server "$@"

[private]
[positional-arguments]
test-web *args: _ensure-deps
    ./scripts/test-closed-web.sh "$@"

[private]
[positional-arguments]
test-web-all *args: _ensure-deps
    ./scripts/test-closed-web.sh --all "$@"

[private]
smoke url="http://localhost:3000":
    python3 scripts/smoke.py "{{ url }}"

[private]
smoke-isolated:
    python3 scripts/smoke.py --ephemeral

[private]
build: _ensure-deps
    cargo build --manifest-path "{{ workspace_manifest }}" --workspace --all-targets
    just build-web-fast

[private]
build-web: _ensure-deps
    ./scripts/build-web.sh --tree-shake --source-maps

[private]
build-web-fast: _ensure-deps
    ./scripts/build-web.sh --fast --source-maps

[private]
[positional-arguments]
podman-smoke tag="local":
    bash scripts/smoke-images.sh "$1"

[private]
_ensure-deps:
    @if [ ! -x social-app/node_modules/.bin/expo ]; then \
        echo "首次运行，正在安装前端依赖…"; \
        just setup; \
    else \
        just _ensure-locales; \
    fi
    @mkdir -p social-app/node_modules/react-native-worklets/.worklets

[private]
_ensure-locales:
    @{{ web_env }} node ../scripts/ensure-locales.cjs

[private]
_ensure-sync:
    @if [ ! -f "{{ sync_config }}" ]; then \
        echo "未找到校园源配置，正在生成默认配置…"; \
        {{ sync }} init; \
    fi
