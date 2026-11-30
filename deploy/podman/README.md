# Podman 打包与运行

## GitHub Actions

Open Campus 发布 `ghcr.io/open-ncut/open-campus-server`、`ghcr.io/open-ncut/open-campus-edge` 和 `ghcr.io/open-ncut/open-campus-push-relay`。Campus Sync 发布 `ghcr.io/open-ncut/campus-sync`。两个仓库使用相同的标签规则。

| 触发 | GHCR 标签 |
| --- | --- |
| `main` | `main`、`latest`、`sha-<完整提交 SHA>` |
| `staging` | `staging`、`staging-sha-<完整提交 SHA>` |
| `v*` Git tag | 版本名、`sha-<完整提交 SHA>` |
| Pull request | 构建并验证镜像 |

默认构建 `linux/amd64`。在 Actions 中从上述分支或版本标签手动运行流水线，可以选择 `linux/amd64,linux/arm64` 发布双架构 OCI manifest。每次发布的标签对应当次选择的架构集合。私有 GHCR 包可用有读取权限的凭证登录。

Web 网关将公共站点地址写入 Expo Web 构建。发布前，在 Open Campus 仓库的 Actions Variables 设置下表中的变量。缺省值适用于本机 `http://localhost:8080`，域名为 `campus.local`。

| 构建渠道 | 公共地址 | 服务域名 |
| --- | --- | --- |
| `main` 与版本标签 | `OPEN_CAMPUS_PUBLIC_URL`，如 `https://campus.example.edu` | `OPEN_CAMPUS_DOMAIN`，如 `campus.example.edu` |
| `staging` | `OPEN_CAMPUS_STAGING_PUBLIC_URL` | `OPEN_CAMPUS_STAGING_DOMAIN` |

如需公开联系邮箱，设置 `EXPO_PUBLIC_OPEN_CAMPUS_SUPPORT_EMAIL`。运行时的 API、同步器地址与域名应与同一渠道的 Web 构建配置一致。

## 本地构建

```bash
git submodule update --init --recursive
just podman-build
just podman-smoke
```

构建站点版本时，为 `just podman-build` 设置 `OPEN_CAMPUS_PUBLIC_URL` 和 `OPEN_CAMPUS_DOMAIN`。采集器可在 [Campus Sync 仓库](https://github.com/open-ncut/campus-sync)单独运行 `just podman-build`。

## 运行

以下命令在 Open Campus 仓库根目录运行。准备配置后，在 `server.env` 中填写公共地址、域名与密钥。将 `sources.toml` 的 `[storage]` 下的 `public_url` 和 `domain` 配成同样的值。使用本机缺省 Web 构建时，将 `server.env` 的公共地址设为 `http://localhost:8080`，域名设为 `campus.local`。

```bash
config_dir="${XDG_CONFIG_HOME:-$HOME/.config}/open-campus"
install -d -m 0700 "$config_dir"
install -m 0600 deploy/closed/server.env.example "$config_dir/server.env"
(umask 077; podman run --rm --entrypoint cat ghcr.io/open-ncut/campus-sync:latest \
  /usr/share/doc/campus-sync/sources.example.toml > "$config_dir/sources.toml")
```

API 只接入内部网络。网关接入两个网络，通过反向代理提供页面和 API。采集器独立访问校园源，与 API 共用数据卷。以下命令使用 rootless Podman 和 Netavark 网络后端，并将宿主用户映射为镜像内的 UID `10001`。

```bash
podman network create --internal open-campus-internal
podman network create open-campus-ingress
podman volume create open-campus-data

podman run -d --name open-campus-api --restart unless-stopped --cap-drop=all \
  --userns keep-id:uid=10001,gid=10001 --network open-campus-internal \
  --env-file "$config_dir/server.env" -e OPEN_CAMPUS_HOST=0.0.0.0 -e OPEN_CAMPUS_PORT=3000 \
  --health-cmd 'curl -fsS http://127.0.0.1:3000/health' --health-interval 30s --health-timeout 3s \
  -v open-campus-data:/var/lib/open-campus \
  ghcr.io/open-ncut/open-campus-server:latest

podman run -d --name open-campus-edge --restart unless-stopped --cap-drop=all \
  --userns keep-id:uid=10001,gid=10001 --network open-campus-ingress --network open-campus-internal \
  -p 127.0.0.1:8080:8080 ghcr.io/open-ncut/open-campus-edge:latest

podman run -d --name campus-sync --restart unless-stopped --cap-drop=all \
  --userns keep-id:uid=10001,gid=10001 --env-file "$config_dir/server.env" \
  -v open-campus-data:/var/lib/open-campus \
  -v "$config_dir/sources.toml:/etc/open-campus/sources.toml:ro,Z" \
  ghcr.io/open-ncut/campus-sync:latest

curl -fsS http://127.0.0.1:8080/health
```

本地构建可直接使用对应的 `localhost/<镜像名>:local`。公开站点由宿主 TLS 代理转发到 `127.0.0.1:8080`。升级时拉取所需标签，保留配置与 `open-campus-data`，按 API、网关、采集器的顺序重新创建容器。网关启动时通过容器名解析 API 地址。

可在启动新版采集容器前运行 `just --justfile deploy/podman/justfile repair-post-text`，用已拉取的采集镜像修复数据卷中的存量主帖和评论。命令接受镜像引用作为参数，可指定 `sha-<提交 SHA>` 标签。

### 可选原生推送

按照[原生推送配置](../closed/README.md#原生推送)准备 `push.env` 与提供商密钥。API 通过 `--env-file` 加载包含同一 `OPEN_CAMPUS_PUSH_WORKER_TOKEN` 的 API 专用配置。中继加入网关的网络命名空间，用默认地址 `http://127.0.0.1:3000` 访问网关的回环推送端口。

```bash
podman run -d --name open-campus-push-relay --restart unless-stopped --cap-drop=all \
  --userns keep-id:uid=10001,gid=10001 --network container:open-campus-edge \
  --env-file "$config_dir/push.env" -v "$config_dir/push-keys:/etc/open-campus/push:ro,Z" \
  ghcr.io/open-ncut/open-campus-push-relay:latest
```

在 `push.env` 中填写容器内的密钥路径。重建网关后，重新创建中继以加入新的网络命名空间。
