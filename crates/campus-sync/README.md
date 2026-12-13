# campus-sync

多校校园动态同步与媒体本地化工具（`crates/campus-sync`）。按 `sources.toml` 采集哆啦校圈（`dlxy`）与校园喵（`xym`），将所有外部图片、头像和校徽下载校验为本地内容寻址 Blob（`/blobs/<cid>`）后写入共享 SQLite（下载失败直接丢弃，绝不写外链）。

## 快速命令（在 `open-campus/` 根目录执行）

```bash
just schools                    # 查看高校源与启用状态（首次自动初始化 sources.toml）
just enable bupt-xym bjut-xym   # 一键启用其他高校（无需重启后端即可在站内 Feeds 页搜到）
just sync --pages 1             # 执行一次同步
just watch                      # 常驻后台按周期同步
```

## CLI 子命令速查 (`cargo run -p campus-sync -- ...`)

| 子命令 | 说明 |
| :--- | :--- |
| `init [--force]` | 生成默认 `sources.toml` |
| `config list \| show \| enable <keys> \| disable <keys> \| add <key> ...` | 查询或增删启停高校源 |
| `schools [--driver xym] [--live]` | 查看内置或上游在线高校目录 |
| `sync [keys...] [--all] [--pages N] [--incremental] [--dry-run]` | 单次同步帖子、评论与媒体 |
| `daemon [--incremental]` | 常驻后台守护同步 |
| `status [--history N] [--json]` | 查看游标、帖数、媒体统计与运行历史 |
| `media-failures [--all] [--source <key>] [--clear]` | 查看或清理图片下载失败冷却缓存 |
| `verify` / `audit` / `backfill-media [--dry-run]` | 校验 CID 哈希完整性 / 审计零外链 / 历史外链回填 |
| `digest [--events] [--hours 24]` | 从本地库生成热门简报或跨平台事件时间线 |
| `export -o backup.jsonl` / `pack -o campus.tar` | 导出 JSONL 归档或含图片的离线 TAR 资料包 |
| `prune [--older-than-days 14] [--dry-run]` | 清理无本地互动的旧外校帖 |

开发检查：`just quick campus-sync`、`cargo test -p campus-sync`；容器镜像名为 `localhost/open-campus-sync:<tag>`。
