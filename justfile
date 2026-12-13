# Open Campus 单仓开发命令入口（Rust Workspace + social-app 前端 + push-relay）
#
# 直接运行 `just` 查看全部命令；首次使用直接 `just dev` 即可。

set shell := ["bash", "-euo", "pipefail", "-c"]

web_env := "./scripts/web-env.sh"
workspace_manifest := "Cargo.toml"
sync_config := "sources.toml"
sync := "cargo run --quiet --manifest-path " + workspace_manifest + " -p campus-sync -- --config " + sync_config + " --db server/data/open-campus.db --blob-dir server/data/blobs"

[private]
default:
    @echo "Open Campus 开发命令（首次运行：just dev；全量门禁：just ci）"
    @echo
    @just --list --unsorted

# 安装前端依赖并编译多语言资源（首次使用）
[group('开始')]
setup:
    {{ web_env }} pnpm install --frozen-lockfile
    @just _ensure-locales
    @if [ ! -f "{{ sync_config }}" ]; then \
        {{ sync }} init; \
    fi

# 启动完整开发环境（后端 + Web，首次会自动安装依赖）
[group('开始')]
dev: _ensure-deps
    ./scripts/dev.sh

# 只启动 Rust 后端（默认 http://localhost:3000）
[group('运行')]
server:
    cd server && cargo run -p open-campus-server

# 只启动 Web 前端（默认 http://localhost:8081）
[group('运行')]
[positional-arguments]
web *args: _ensure-deps
    ./scripts/expo-web.sh "$@"

# 运行 Android 开发客户端（复用原生构建产物；无原生改动时直接装缓存 APK）
[group('运行')]
android *args: _ensure-deps
    {{ web_env }} pnpm android {{ args }}

# 只启动 Metro，连接已安装的 Android 开发客户端（不重新安装 APK）
[group('运行')]
android-start *args: _ensure-deps
    {{ web_env }} expo start --dev-client {{ args }}

# 运行 Android release 包（真机联调；默认构建全部 ABI）
[group('运行')]
android-prod *args: _ensure-deps
    {{ web_env }} pnpm android:prod {{ args }}

# 增量重新生成 Android 原生工程（保留 android/app/build 与 .cxx，避免全量重编）
[group('运行')]
android-prebuild *args: _ensure-deps
    {{ web_env }} pnpm prebuild:incremental --platform android {{ args }}

# 同上，并启用预编译头（Expo 实验特性，C++ 编译更快；原生库报错时去掉）
[group('运行')]
android-prebuild-pch *args: _ensure-deps
    EXPO_USE_ANDROID_PRECOMPILED_HEADERS=1 {{ web_env }} pnpm prebuild:incremental --platform android {{ args }}

# 清空本地 Android APK 缓存（下次运行会重新走 Gradle）
[group('构建')]
android-cache-clear:
    rm -rf social-app/.expo/build-cache

# 同步一次校园动态与媒体（可加 --pages 1 / --retry-media-failures）
[group('校园源')]
sync *args: _ensure-sync
    {{ sync }} sync {{ args }}

# 持续后台同步（Ctrl+C 退出）
[group('校园源')]
watch *args: _ensure-sync
    {{ sync }} daemon {{ args }}

# 查看同步进度与媒体统计（默认显示最近 5 次运行）
[group('校园源')]
status *args: _ensure-sync
    {{ sync }} status {{ args }}

# 查看学校源与启用状态
[group('校园源')]
schools: _ensure-sync
    {{ sync }} config list

# 启用学校源（如：just enable bupt-xym bjut-xym）
[group('校园源')]
enable +keys: _ensure-sync
    {{ sync }} config enable {{ keys }}

# 停用学校源
[group('校园源')]
disable +keys: _ensure-sync
    {{ sync }} config disable {{ keys }}

# 离线修复已同步主帖和评论的标签及回复前缀
[group('校园源')]
[positional-arguments]
repair-post-text *args: _ensure-sync
    {{ sync }} repair-post-text "$@"

# 校验本地媒体文件完整性
[group('校园源')]
verify *args: _ensure-sync
    {{ sync }} verify {{ args }}

# 回填旧库中的外链图片/头像为本地 Blob（可加 --dry-run）
[group('校园源')]
sync-backfill *args: _ensure-sync
    {{ sync }} backfill-media {{ args }}

# 审计是否仍有外链或缺失 Blob（有违规则退出码非 0）
[group('校园源')]
audit *args: _ensure-sync
    {{ sync }} audit {{ args }}

# 查看/清理媒体下载失败负缓存（可加 --all / --source ncut-dlxy / --clear）
[group('校园源')]
media-failures *args: _ensure-sync
    {{ sync }} media-failures {{ args }}

# 导出帖子与评论为 JSONL 备份
[group('校园源')]
backup output="server/data/backup.jsonl" *args: _ensure-sync
    {{ sync }} export --output "{{ output }}" {{ args }}

# 封闭性策略、部署边界、全仓 Rust 格式/Clippy 与前端 Lint/TypeScript 全量检查
[group('测试与检查')]
check: _ensure-deps
    ./scripts/check-closed-web.sh
    ./scripts/check-brand-links.sh
    ./scripts/check-frontend-conventions.sh
    ./scripts/check-intl-catalog.sh
    just check-rust
    ./deploy/closed/verify.sh
    just lint-web

# 检查全仓 Rust 依赖边界、格式和 Clippy（含 server / campus-sync / dlxy-reader / xym-reader）
[group('测试与检查')]
check-rust:
    ./scripts/check-closed-server.sh
    cargo fmt --manifest-path "{{ workspace_manifest }}" --all -- --check
    cargo clippy --manifest-path "{{ workspace_manifest }}" --workspace --all-targets -- -D warnings

# 只检查后端 server 包（快速）
[group('测试与检查')]
check-server:
    ./scripts/check-closed-server.sh
    cargo fmt --manifest-path "{{ workspace_manifest }}" -p open-campus-server -- --check
    cargo clippy --manifest-path "{{ workspace_manifest }}" -p open-campus-server --all-targets -- -D warnings

# 前端 Oxlint 与 Web TypeScript 类型检查
[group('测试与检查')]
lint-web: _ensure-deps
    {{ web_env }} oxlint --quiet src modules
    {{ web_env }} node scripts/check-sentry-browser-version.mjs
    {{ web_env }} tsc --project ./tsconfig.check.web.json --incremental --tsBuildInfoFile node_modules/.cache/open-campus-web.tsbuildinfo

# 校验封闭部署的 systemd/nginx/nftables 出网边界
[group('测试与检查')]
verify-deploy:
    ./deploy/closed/verify.sh

# 格式化全仓 Rust 代码
[group('测试与检查')]
fmt:
    cargo fmt --manifest-path "{{ workspace_manifest }}" --all

# 运行全仓 Rust 单测（server + campus-sync + readers）与前端核心单测
[group('测试与检查')]
test: test-rust test-web

# 运行全仓 Rust 单元测试与文档测试
[group('测试与检查')]
test-rust:
    cargo test --manifest-path "{{ workspace_manifest }}" --workspace
    cargo test --manifest-path "{{ workspace_manifest }}" --doc --workspace

# 只运行 Rust 后端单元测试（可加过滤条件）
[group('测试与检查')]
[positional-arguments]
test-server *args:
    cargo test --manifest-path "{{ workspace_manifest }}" -p open-campus-server "$@"

# 运行 Open Campus 封闭模式与信息流相关前端单测（快速）
[group('测试与检查')]
[positional-arguments]
test-web *args: _ensure-deps
    ./scripts/test-closed-web.sh "$@"

# 运行 social-app 全量 230+ 组 Jest 单元测试
[group('测试与检查')]
[positional-arguments]
test-web-all *args: _ensure-deps
    ./scripts/test-closed-web.sh --all "$@"

# 一键执行全部本地 CI 门禁（check + test + 隔离冒烟测试）
[group('测试与检查')]
ci: check test smoke-isolated

# 对运行中的后端做 HTTP XRPC 冒烟测试
[group('测试与检查')]
smoke url="http://localhost:3000":
    python3 scripts/smoke.py "{{ url }}"

# 自动拉起临时隔离后端并跑完整 HTTP XRPC 冒烟测试（不污染本地数据）
[group('测试与检查')]
smoke-isolated:
    python3 scripts/smoke.py --ephemeral

# 全栈 E2E 测试（可加 --with-dlxy --with-xym --clear-metro-cache）
[group('测试与检查')]
e2e *args: _ensure-deps
    python3 scripts/e2e.py {{ args }}

# 构建开发版 Rust 全仓与快速 Web 静态产物
[group('构建')]
build: _ensure-deps
    cargo build --manifest-path "{{ workspace_manifest }}" --workspace --all-targets
    just build-web-fast

# 打包生产级 Web 静态文件（含实验性 tree shaking、字体哈希重写与封闭性校验）
[group('构建')]
build-web: _ensure-deps
    EXPO_UNSTABLE_METRO_OPTIMIZE_GRAPH=1 EXPO_UNSTABLE_TREE_SHAKING=1 {{ web_env }} expo export --platform web --source-maps
    {{ web_env }} node ./scripts/post-web-build.js
    ./scripts/check-closed-web.sh --dist
    ./scripts/check-brand-links.sh

# 快速打包 Web 静态文件（跳过实验性 tree shaking，约 6s，用于本地开发）
[group('构建')]
build-web-fast: _ensure-deps
    {{ web_env }} expo export --platform web --source-maps
    {{ web_env }} node ./scripts/post-web-build.js
    ./scripts/check-closed-web.sh --dist
    ./scripts/check-brand-links.sh

# 构建生产部署全套产物（Release server + campus-sync + Web 静态包 + 部署校验）
[group('构建')]
release: _ensure-deps
    cargo build --release --manifest-path "{{ workspace_manifest }}" --workspace
    just build-web
    ./deploy/closed/verify.sh

# 用 Podman 打包 API、Web 网关、推送中继与校园源同步器
[group('构建')]
[positional-arguments]
podman-build tag="local":
    bash scripts/build-images.sh "$1"

# 用 Podman 启动临时实例并验证全部镜像
[group('构建')]
[positional-arguments]
podman-smoke tag="local":
    bash scripts/smoke-images.sh "$1"

# 清理构建产物（保留 server/data 本地数据）
[group('构建')]
clean:
    cargo clean --manifest-path "{{ workspace_manifest }}"
    rm -rf social-app/dist social-app/bskyweb/static/_expo social-app/bskyweb/static/assets
    rm -f social-app/bskyweb/templates/scripts.html social-app/bskyweb/templates/fonts.html

# 首次运行时自动安装前端依赖
[private]
_ensure-deps:
    @if [ ! -x social-app/node_modules/.bin/expo ]; then \
        echo "首次运行，正在安装前端依赖…"; \
        just setup; \
    else \
        just _ensure-locales; \
    fi
    # worklets bundle mode 不会自己创建输出目录，缺失时 Metro 会报 ENOENT
    @mkdir -p social-app/node_modules/react-native-worklets/.worklets

# postinstall 可能已编译翻译；切换分支后也检查每个语言的输出。
[private]
_ensure-locales:
    @{{ web_env }} node ../scripts/ensure-locales.cjs

# 首次同步时自动生成校园源配置
[private]
_ensure-sync:
    @if [ ! -f "{{ sync_config }}" ]; then \
        echo "未找到校园源配置，正在生成默认配置…"; \
        {{ sync }} init; \
    fi
