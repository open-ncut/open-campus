# dlxy-reader

[![CI](https://github.com/open-ncut/dlxy-reader/actions/workflows/ci.yml/badge.svg)](https://github.com/open-ncut/dlxy-reader/actions/workflows/ci.yml)

读取哆啦校圈帖子的 Rust 只读库。支持拉时间线、帖子详情、评论、话题和热榜，正文会自动解密。

## 添加依赖

```toml
[dependencies]
dlxy-reader = { git = "https://github.com/open-ncut/dlxy-reader.git", branch = "main" }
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

运行内置终端阅读器：`just demo --pages 2 --with-comments`

常用命令：`just test` 测试 、`just check` 格式与检查 、`just build` 构建 。
