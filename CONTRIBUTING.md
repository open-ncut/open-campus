# 参与贡献

感谢你参与 Open Campus。本文说明本地开发、提交与协作的基本约定，更多命令与调试细节见 [本地开发](docs/development.md)。

## 项目结构

- `server/`：Rust 后端，提供兼容 ATProto 的 XRPC 服务。
- `social-app/`：Expo Web 前端，以 git submodule 形式引入。
- `push-relay/`：Go 编写的 APNs/FCM 推送中继。
- `scripts/`：开发、检查、冒烟与 E2E 脚本；`deploy/` 放生产部署配置。

## 环境要求

- Rust stable（后端使用 edition 2024）。
- Node.js 24.22.1（见根目录 `.nvmrc`）。
- pnpm 12.16.1（与 `social-app/package.json` 的 `devEngines.packageManager` 一致）。
- Go 1.26（以 `push-relay/go.mod` 为准；只在改动 `push-relay/` 时需要）。
- 可选：`ffmpeg` 与 `ffprobe`，用于站内视频上传和转码；缺少时相关能力自动关闭。
- `just` 命令入口，以及本机可用的 Python 3（冒烟测试使用）。

## 克隆与初始化

完整克隆（包含前端子模块）：

```bash
git clone --recursive https://github.com/open-ncut/open-campus.git
cd open-campus
```

已经克隆但子模块为空时，补一次初始化：

```bash
git submodule update --init --recursive
```

首次启动会安装前端依赖并编译多语言资源，也可以手动执行 `just setup`。

## 本地开发

```bash
just dev
```

该命令会同时启动 Rust 后端和 Expo Web 前端，默认地址为：

- 后端：`http://localhost:3000`
- 前端：`http://localhost:8081`

端口可用 `OPEN_CAMPUS_PORT` 和 `OPEN_CAMPUS_WEB_PORT` 覆盖。只启动其中一个时用 `just server` 或 `just web`；运行 `just` 可查看全部命令。

## 提交前检查

提交前至少运行以下命令：

| 命令 | 作用 |
| :--- | :--- |
| `just check` | 封闭策略与部署边界检查、Rust 格式与 Clippy、前端 Oxlint 与 TypeScript 检查。 |
| `just test` | 运行后端单测和前端核心单测。 |
| `just ci` | 一键执行 `check`、`test` 和隔离冒烟测试，与 CI 门禁一致。 |

只改一个模块时，可以先跑 `just check-server` 或 `just lint-web` 快速自查，但合入前仍需通过完整检查。

## 提交规范

使用 [Conventional Commits](https://www.conventionalcommits.org/)，常用类型包括 `feat`、`fix`、`ci`、`docs`、`style`、`build`、`chore`。例如：

```text
feat(server): 支持按来源过滤 Feed
fix(web): 修正视频播放进度
```

一个提交只做一件事，避免把格式化、重构和功能改动混在一起；提交信息使用中文或英文均可，但要与仓库现有风格保持一致。

## 分支与 PR

- 从最新的 `main` 开分支，不要直接向 `main` push。
- 分支名建议使用 `feat/`、`fix/`、`docs/`、`chore/` 等前缀，并简短描述改动。
- 提交 PR 时使用组织的 PR 模板，写清改动内容、验证方式和关联 Issue。
- CI 通过并完成必要的 review 后再合并。

## 安全与隐私

- 不要提交 token、密码、私钥、学号等敏感信息，也不要把本地数据目录或数据库文件带进提交。
- 发现安全漏洞请按组织的[安全说明](https://github.com/open-ncut/.github/blob/main/SECURITY.md)私下上报，不要发公开 Issue。

## 子模块

`social-app/` 是子模块。修改前端时，先在 `social-app/` 仓库内提交并通过该仓库的检查，再回到父仓库更新子模块指针：

```bash
git -C social-app switch open-campus
git -C social-app pull
# 在 social-app 中完成修改并提交
git add social-app
```

父仓库的提交只记录新的子模块指针，不要把子模块内的文件直接复制到父仓库。
