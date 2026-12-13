# xym-reader

读取「校园喵」校园墙小程序帖子的 Rust 只读库（单仓 `crates/xym-reader`）。支持时间线、帖子详情、评论、话题、学校、板块和热榜，核心接口匿名可读、全明文。

## Workspace 内引用

```toml
[dependencies]
xym-reader = { path = "../xym-reader" }
```

## 快速上手

```rust
use xym_reader::{SyncConfig, XymClient};

fn main() -> xym_reader::Result<()> {
    let client = XymClient::new(SyncConfig::default())?; // 默认北方工业大学 (school_id = 3)
    let posts = client.fetch()?;
    println!("拉到 {} 条帖子", posts.len());
    Ok(())
}
```

## 文档

- [使用指南](docs/api.md)：常用方法、配置和分页
- [工作原理](docs/how-it-works.md)：请求地址、去重规则和限制
- [逆向笔记](docs/reverse-engineering.md)：接口、解包和字段映射

## 演示与开发

在 `open-campus/` 根目录运行内置终端阅读器与示例：

```bash
cargo run -p xym-reader --example xym-tui -- --pages 2 --with-comments
cargo run -p xym-reader --example fetch
cargo run -p xym-reader --example detail -- --post-id 383848
cargo run -p xym-reader --example meta -- 3
```

常用命令：`just quick xym-reader`（检查）、`cargo test -p xym-reader`（测试）。
