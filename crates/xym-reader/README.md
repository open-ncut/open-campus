# xym-reader

[![CI](https://github.com/open-ncut/xym-reader/actions/workflows/ci.yml/badge.svg)](https://github.com/open-ncut/xym-reader/actions/workflows/ci.yml)

读取「校园喵」校园墙小程序帖子的 Rust 只读库。支持时间线、帖子详情、评论、话题、学校、板块和热榜，核心接口匿名可读、全明文。

## 添加依赖

```toml
[dependencies]
xym-reader = { git = "https://github.com/open-ncut/xym-reader.git", branch = "main" }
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

运行内置终端阅读器：`just demo --pages 2 --with-comments`

其他示例：`cargo run --example fetch`、`cargo run --example detail -- --post-id 383848`、`cargo run --example meta -- 3`。

常用命令：`just test` 测试、`just check` 格式与检查、`just build` 构建。
