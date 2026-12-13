#!/usr/bin/env bash
# Enforce closed-mode dependency and lockfile invariants on open-campus-server.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
manifest="$root/Cargo.toml"
lockfile="$root/Cargo.lock"

dependencies="$(cargo tree --manifest-path "$manifest" -p open-campus-server -e normal --locked)"
if grep -E 'reqwest|dlxy-reader|xym-reader|campus-sync' <<< "$dependencies"; then
  echo "error: open-campus-server 生产依赖禁止包含外部 HTTP 客户端或采集组件（reqwest / dlxy-reader / xym-reader / campus-sync）" >&2
  exit 1
fi

if grep -q 'source = "git+' "$lockfile"; then
  echo "error: Cargo.lock 禁止包含外部 git 依赖（所有内部库均应在 workspace 内统一管理）" >&2
  exit 1
fi

echo "closed-server check passed"
