# xym-reader 开发命令

set shell := ["bash", "-euo", "pipefail", "-c"]

[private]
default:
    @just --list --unsorted

# 代码格式检查与 Clippy 静态检查（与 CI 一致）
[group('开发')]
check:
    cargo fmt --all -- --check
    cargo clippy --all-targets -- -D warnings

# 运行单元测试与文档测试
[group('开发')]
test:
    cargo test --all-targets
    cargo test --doc

# 一键执行全部本地 CI 门禁（check + test）
[group('开发')]
ci: check test

# 格式化代码
[group('开发')]
fmt:
    cargo fmt --all

# 开发模式构建（含示例与测试目标）
[group('构建')]
build:
    cargo build --all-targets

# Release 优化构建
[group('构建')]
release:
    cargo build --release --all-targets

# 清理构建产物
[group('构建')]
clean:
    cargo clean

# 运行 TUI 演示（例如 just demo --pages 2 --with-comments）
[group('演示')]
demo *args:
    cargo run --example tui -- {{args}}

# 运行指定示例（fetch / detail / meta / tui）
[group('演示')]
example name *args:
    cargo run --example "{{name}}" -- {{args}}
