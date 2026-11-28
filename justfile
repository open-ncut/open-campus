# open-campus task runner

set shell := ["bash", "-euo", "pipefail", "-c"]

node24_path := justfile_directory() + "/social-app/node_modules/node/bin"

# 默认列出所有可用命令
default:
    @just --list

# 安装前端依赖并编译多语言资源（自动通过 pnpm 12.16.1 获取 Node 24，并清理旧 Metro 缓存避免 worklets ENOENT）
setup:
    npx -y pnpm@12.16.1 --dir social-app install --frozen-lockfile
    npx -y pnpm@12.16.1 --dir social-app intl:compile
    rm -rf /tmp/metro-cache /tmp/metro-file-map-*

# 同时启动 Rust 后端与 social-app Web 开发服务器
dev:
    ./scripts/dev.sh

# 仅启动 Rust XRPC 后端
server:
    cd server && cargo run

# 仅启动 social-app Web 开发服务器（使用项目内 Node 24）
web:
    cd social-app && PATH="{{node24_path}}:$PATH" BROWSER=none EXPO_PUBLIC_OPEN_CAMPUS_SERVICE=http://localhost:3000 EXPO_PUBLIC_OPEN_CAMPUS_DID=did:web:campus.local EXPO_PUBLIC_BLUESKY_PROXY_DID=did:web:campus.local ./node_modules/.bin/expo start --web

# 构建后端与 Web 静态包
build: build-server build-web

# 构建 Rust 后端
build-server:
    cargo build --manifest-path server/Cargo.toml --all-targets

# Release 优化构建 Rust 后端
release:
    cargo build --manifest-path server/Cargo.toml --release --all-targets

# 构建 social-app Web 静态包
build-web:
    cd social-app && PATH="{{node24_path}}:$PATH" EXPO_UNSTABLE_METRO_OPTIMIZE_GRAPH=1 EXPO_UNSTABLE_TREE_SHAKING=1 ./node_modules/.bin/expo export --platform web

# 运行后端测试
test:
    cargo test --manifest-path server/Cargo.toml

# 对运行中的后端执行 HTTP 冒烟测试（默认 http://localhost:3000）
smoke url="http://localhost:3000":
    python3 scripts/smoke.py "{{url}}"

# 一键启动独立前后端并跑全栈 E2E 冒烟测试（后端 XRPC + Metro Web 打包验证）
e2e *args:
    python3 scripts/e2e.py {{args}}

# 一键全栈 E2E 测试（含真实 dlxy-reader 校圈同步）
e2e-live:
    python3 scripts/e2e.py --with-dlxy

# 一键全栈 E2E 测试（含真实 xym-reader 校园喵同步）
e2e-live-xym:
    python3 scripts/e2e.py --with-xym

# 一键全栈 E2E 测试（同时含两个真实来源同步）
e2e-live-all:
    python3 scripts/e2e.py --with-dlxy --with-xym

# 静态检查（Rust fmt/clippy + Web TypeScript）
check: check-server check-web

# Rust 格式与 Clippy 检查
check-server:
    cargo fmt --manifest-path server/Cargo.toml --check
    cargo clippy --manifest-path server/Cargo.toml --all-targets -- -D warnings

# Web TypeScript 类型检查
check-web:
    cd social-app && PATH="{{node24_path}}:$PATH" ./node_modules/.bin/tsc --project ./tsconfig.check.web.json

# 格式化 Rust 代码
fmt:
    cargo fmt --manifest-path server/Cargo.toml

# 手动触发一次 dlxy-reader 校圈同步（需后端正在运行）
sync pages="2":
    curl -sS -X POST "http://localhost:3000/admin/sync/dlxy?pages={{pages}}" | jq .

# 手动触发一次 xym-reader 校园喵同步（需后端正在运行）
sync-xym pages="2":
    curl -sS -X POST "http://localhost:3000/admin/sync/xym?pages={{pages}}" | jq .

# 查看 dlxy-reader 同步状态
sync-status:
    curl -sS "http://localhost:3000/admin/sync/status" | jq .

# 查看 xym-reader 同步状态
sync-status-xym:
    curl -sS "http://localhost:3000/admin/sync/xym/status" | jq .

# 查看两个来源的同步状态
sync-status-all:
    curl -sS "http://localhost:3000/admin/sync/status/all" | jq .

# 清理构建产物（保留本地 SQLite 数据）
clean:
    cargo clean --manifest-path server/Cargo.toml
    rm -rf social-app/dist
