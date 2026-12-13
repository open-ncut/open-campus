# dlxy-reader

读取哆啦校圈帖子的 Rust 只读库（单仓 `crates/dlxy-reader`）。支持拉时间线、帖子详情、评论、话题和热榜，正文会自动解密。

## Workspace 内引用

```toml
[dependencies]
dlxy-reader = { path = "../dlxy-reader" }
```

## 快速上手

```rust
use dlxy_reader::{SyncConfig, XiaoquanClient};

fn main() -> dlxy_reader::Result<()> {
    let client = XiaoquanClient::new(SyncConfig::default())?;
    let posts = client.fetch()?;
    println!("拉到 {} 条帖子", posts.len());
    Ok(())
}
```

## 文档

- [使用指南](docs/api.md)：常用方法和配置
- [工作原理](docs/how-it-works.md)：请求地址、解密和限制
- [逆向笔记](docs/reverse-engineering.md)：接口与加密算法速查

## 演示与开发

在 `open-campus/` 根目录运行内置终端阅读器：

```bash
cargo run -p dlxy-reader --example dlxy-tui -- --pages 2 --with-comments
```

常用命令：`just quick dlxy-reader`（检查）、`cargo test -p dlxy-reader`（测试）。
