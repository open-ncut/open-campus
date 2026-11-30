#!/usr/bin/env bash
# Enforce closed-mode dependency and lockfile invariants on open-campus-server.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
manifest="$root/server/Cargo.toml"
lockfile="$root/server/Cargo.lock"

dependencies="$(cargo tree --manifest-path "$manifest" -e normal --locked)"
if grep -E 'reqwest|dlxy-reader|xym-reader' <<< "$dependencies"; then
  echo "error: open-campus-server 生产依赖禁止包含外部 HTTP 客户端或上游采集库（reqwest / dlxy-reader / xym-reader）" >&2
  exit 1
fi

for pkg in dlxy-reader xym-reader; do
  if ! grep -A 3 "name = \"$pkg\"" "$lockfile" | grep -q 'source = "git+https://github.com/open-ncut/'; then
    echo "error: server/Cargo.lock 中 $pkg 缺少远端 git source（请勿提交本地 path patch 锁文件）" >&2
    exit 1
  fi
done

echo "closed-server check passed"
