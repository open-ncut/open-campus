# Open Campus 开发命令入口
#
# 直接运行 `just` 查看全部命令；首次使用直接 `just dev` 即可。

set shell := ["bash", "-euo", "pipefail", "-c"]

pnpm := "npx -y pnpm@12.16.1"
server_manifest := "server/Cargo.toml"
sync_manifest := "../campus-sync/Cargo.toml"
sync_config := "../campus-sync/sources.toml"
sync := "cargo run --quiet --manifest-path " + sync_manifest + " -- --config " + sync_config + " --db server/data/open-campus.db --blob-dir server/data/blobs"

# 显示可用命令
[private]
default:
    @echo "Open Campus 开发命令（首次运行：just dev）"
    @echo
    @just --list --unsorted

# 安装前端依赖并编译多语言资源（首次使用）
[group('开始')]
setup: _check-submodule
    {{ pnpm }} --dir social-app install --frozen-lockfile
    {{ pnpm }} --dir social-app intl:compile
    rm -rf /tmp/metro-cache /tmp/metro-file-map-*

# 启动完整开发环境（后端 + Web，首次会自动安装依赖）
[group('开始')]
dev: _ensure-deps
    ./scripts/dev.sh

# 只启动 Rust 后端（http://localhost:3000）
[group('运行')]
server:
    cd server && cargo run

# 只启动 Web 前端
[group('运行')]
[script('bash')]
web: _ensure-deps
    set -euo pipefail
    cd social-app
    export PATH="$PWD/node_modules/node/bin:$PATH"
    export EXPO_PUBLIC_OPEN_CAMPUS_SERVICE="${EXPO_PUBLIC_OPEN_CAMPUS_SERVICE:-http://localhost:3000}"
    export EXPO_PUBLIC_OPEN_CAMPUS_CLOSED="${EXPO_PUBLIC_OPEN_CAMPUS_CLOSED:-true}"
    export EXPO_PUBLIC_OPEN_CAMPUS_DID="${EXPO_PUBLIC_OPEN_CAMPUS_DID:-did:web:campus.local}"
    export EXPO_PUBLIC_BLUESKY_PROXY_DID="${EXPO_PUBLIC_BLUESKY_PROXY_DID:-did:web:campus.local}"
    export EXPO_PUBLIC_PLC_DIRECTORY_URL="${EXPO_PUBLIC_PLC_DIRECTORY_URL:-${EXPO_PUBLIC_OPEN_CAMPUS_SERVICE}/plc}"
    export BROWSER="${BROWSER:-none}"
    # Avoid Metro's eval-based lazy bundle loader; the CSP forbids eval().
    export EXPO_NO_METRO_LAZY=1
    ./node_modules/.bin/expo start --web --port "${OPEN_CAMPUS_WEB_PORT:-8081}"

# 同步一次校园动态与媒体（可加 --pages 1）
[group('校园源')]
sync *args: _ensure-sync
    {{ sync }} sync {{ args }}

# 持续后台同步（Ctrl+C 退出）
[group('校园源')]
watch *args: _ensure-sync
    {{ sync }} daemon {{ args }}

# 查看同步进度与媒体统计
[group('校园源')]
status: _ensure-sync
    {{ sync }} status --history 5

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

# 校验本地媒体文件完整性
[group('校园源')]
verify: _ensure-sync
    {{ sync }} verify

# 回填旧库中的外链图片/头像为本地 Blob（可加 --dry-run）
[group('校园源')]
sync-backfill *args: _ensure-sync
    {{ sync }} backfill-media {{ args }}

# 审计是否仍有外链或缺失 Blob（有违规则退出码非 0）
[group('校园源')]
audit *args: _ensure-sync
    {{ sync }} audit {{ args }}

# 导出帖子与评论为 JSONL 备份
[group('校园源')]
backup output="server/data/backup.jsonl" *args: _ensure-sync
    {{ sync }} export --output "{{ output }}" {{ args }}

# 运行后端单元测试
[group('测试与构建')]
test:
    cargo test --manifest-path "{{ server_manifest }}"

# 格式、Clippy 与 TypeScript 检查
[group('测试与构建')]
check: _ensure-deps
    ./scripts/check-closed-web.sh
    cargo fmt --manifest-path "{{ server_manifest }}" --check
    cargo clippy --manifest-path "{{ server_manifest }}" --all-targets -- -D warnings
    cd social-app && PATH="$PWD/node_modules/node/bin:$PATH" ./node_modules/.bin/tsc --project ./tsconfig.check.web.json

# 校验封闭部署的 systemd/nftables 出网边界
[group('测试与构建')]
verify-deploy:
    ./deploy/closed/verify.sh

# 格式化 Rust 代码
[group('测试与构建')]
fmt:
    cargo fmt --manifest-path "{{ server_manifest }}"

# 对运行中的后端做冒烟测试
[group('测试与构建')]
smoke url="http://localhost:3000":
    python3 scripts/smoke.py "{{ url }}"

# 全栈 E2E 测试（可加 --with-dlxy --with-xym）
[group('测试与构建')]
e2e *args: _ensure-deps
    python3 scripts/e2e.py {{ args }}

# 构建后端并打包 Web 静态文件
[group('测试与构建')]
build: _ensure-deps
    cargo build --manifest-path "{{ server_manifest }}" --all-targets
    cd social-app && PATH="$PWD/node_modules/node/bin:$PATH" \
        EXPO_UNSTABLE_METRO_OPTIMIZE_GRAPH=1 \
        EXPO_UNSTABLE_TREE_SHAKING=1 \
        ./node_modules/.bin/expo export --platform web

# 清理构建产物（保留本地数据）
[group('测试与构建')]
clean:
    cargo clean --manifest-path "{{ server_manifest }}"
    rm -rf social-app/dist

# 确认 social-app 子模块已初始化
[private]
_check-submodule:
    @if [ ! -f social-app/package.json ]; then \
        echo "social-app 子模块尚未初始化，请先运行：" >&2; \
        echo "  git submodule update --init --recursive" >&2; \
        exit 1; \
    fi

# 首次运行时自动安装前端依赖
[private]
_ensure-deps: _check-submodule
    @if [ ! -x social-app/node_modules/.bin/expo ]; then \
        echo "首次运行，正在安装前端依赖…"; \
        just setup; \
    fi

# 首次同步时自动生成校园源配置
[private]
_ensure-sync:
    @if [ ! -f "{{ sync_manifest }}" ]; then \
        echo "缺少 campus-sync，请先克隆到 ../campus-sync" >&2; \
        exit 1; \
    fi
    @if [ ! -f "{{ sync_config }}" ]; then \
        echo "未找到校园源配置，正在生成默认配置…"; \
        {{ sync }} init; \
    fi
