# open-campus task runner

set shell := ["bash", "-euo", "pipefail", "-c"]

node24_path := justfile_directory() + "/social-app/node_modules/node/bin"

# 默认列出所有可用命令
default:
    @just --list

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

# 手动触发一次 dlxy-scrape 校圈同步（需后端正在运行）
sync pages="2":
    curl -sS -X POST "http://localhost:3000/admin/sync/dlxy?pages={{pages}}" | jq .

# 查看 dlxy-scrape 同步状态
sync-status:
    curl -sS "http://localhost:3000/admin/sync/status" | jq .

# 清理构建产物（保留本地 SQLite 数据）
clean:
    cargo clean --manifest-path server/Cargo.toml
    rm -rf social-app/dist
