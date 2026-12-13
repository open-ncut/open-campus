#!/usr/bin/env bash
# Open Campus 本地增量 pre-push 门禁。
# 临时跳过：SKIP_CI=1 git push 或 git push --no-verify
set -euo pipefail

if [ "${SKIP_CI:-0}" = "1" ]; then
  echo "[pre-push] SKIP_CI=1，跳过本地门禁检查"
  exit 0
fi

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if command -v ccache >/dev/null 2>&1; then
  mkdir -p "${CCACHE_DIR:-$HOME/.cache/ccache}" 2>/dev/null || true
  [ -w "${CCACHE_DIR:-$HOME/.cache/ccache}" ] || export CCACHE_DIR="${TMPDIR:-/tmp}/open-campus-ccache"
fi

ZERO_OID="0000000000000000000000000000000000000000"
run_rust=0
run_web=0
run_relay=0

classify_files() {
  local file
  while IFS= read -r file; do
    [ -z "$file" ] && continue
    case "$file" in
      Cargo.toml|Cargo.lock|Containerfile|server/*|crates/*|deploy/closed/*|deploy/podman/*|scripts/check-closed-server.sh|scripts/_server-cli.sh|scripts/smoke.py|scripts/e2e.py)
        run_rust=1
        ;;
    esac
    case "$file" in
      social-app/*|.nvmrc|Containerfile|deploy/closed/nginx.conf|deploy/podman/*|scripts/build-web.sh|scripts/check-intl-catalog.sh|scripts/check-closed-web.sh|scripts/check-brand-links.sh|scripts/check-frontend-conventions.sh|scripts/test-closed-web.sh|scripts/web-env.sh|scripts/ensure-locales.cjs)
        run_web=1
        ;;
    esac
    case "$file" in
      push-relay/*|Containerfile)
        run_relay=1
        ;;
    esac
  done
}

collect_range() {
  local local_oid="$1"
  local remote_oid="$2"
  local base=""

  [ "$local_oid" = "$ZERO_OID" ] && return 0

  if [ "$remote_oid" != "$ZERO_OID" ] && git cat-file -e "${remote_oid}^{commit}" 2>/dev/null; then
    base="$remote_oid"
  else
    base="$(git merge-base "$local_oid" origin/main 2>/dev/null || true)"
  fi

  if [ -n "$base" ]; then
    classify_files < <(git diff --name-only "${base}..${local_oid}")
  else
    run_rust=1
    run_web=1
    run_relay=1
  fi
}

if [ -t 0 ]; then
  upstream="$(git rev-parse --abbrev-ref --symbolic-full-name '@{upstream}' 2>/dev/null || echo origin/main)"
  remote_oid="$(git rev-parse "$upstream" 2>/dev/null || echo "$ZERO_OID")"
  collect_range "$(git rev-parse HEAD)" "$remote_oid"
else
  while read -r _local_ref local_oid _remote_ref remote_oid; do
    [ -z "${local_oid:-}" ] && continue
    collect_range "$local_oid" "$remote_oid"
  done
fi

if [ "$run_rust" -eq 0 ] && [ "$run_web" -eq 0 ] && [ "$run_relay" -eq 0 ]; then
  echo "[pre-push] 未检测到需要触发门禁的代码改动，直接放行"
  exit 0
fi

echo "[pre-push] 本地增量门禁：rust=$run_rust web=$run_web push-relay=$run_relay"

if [ "$run_rust" -eq 1 ]; then
  just check-rust
  ./deploy/closed/verify.sh
  just test-rust
fi

if [ "$run_web" -eq 1 ]; then
  just _ensure-deps
  ./scripts/check-closed-web.sh
  ./scripts/check-brand-links.sh
  ./scripts/check-frontend-conventions.sh
  ./scripts/check-intl-catalog.sh
  just lint-web
  just test-web
fi

if [ "$run_relay" -eq 1 ]; then
  (cd push-relay && go vet ./... && go test -race ./...)
fi

echo "[pre-push] 检查通过"
