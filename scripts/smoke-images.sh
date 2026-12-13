#!/usr/bin/env bash
set -euo pipefail

tag="${1:-local}"
prefix="open-campus-smoke-$$"
api="$prefix-api"
edge="$prefix-edge"
internal="$prefix-internal"
ingress="$prefix-ingress"
data="$prefix-data"

cleanup() {
  if [[ "$?" -ne 0 ]]; then
    podman logs "$api" || true
    podman logs "$edge" || true
  fi
  podman rm --force --ignore --time 0 "$edge" "$api" >/dev/null || true
  podman volume rm "$data" >/dev/null 2>&1 || true
  podman network rm "$internal" "$ingress" >/dev/null 2>&1 || true
}
trap cleanup EXIT

podman network create --internal "$internal" >/dev/null
podman network create "$ingress" >/dev/null
podman volume create "$data" >/dev/null
podman run --detach --name "$api" --cap-drop=all --userns keep-id:uid=10001,gid=10001 \
  --network "$internal:alias=open-campus-api" \
  --health-cmd 'curl -fsS http://127.0.0.1:3000/health' --health-interval disable \
  --env OPEN_CAMPUS_PUSH_WORKER_TOKEN=container-smoke-token-for-local-testing \
  --volume "$data:/var/lib/open-campus" "localhost/open-campus-server:$tag" >/dev/null
podman run --detach --name "$edge" --cap-drop=all --userns keep-id:uid=10001,gid=10001 \
  --network "$ingress" --network "$internal" \
  --publish 127.0.0.1::8080 "localhost/open-campus-edge:$tag" >/dev/null

base="http://$(podman port "$edge" 8080/tcp)"
curl --fail --silent --show-error --output /dev/null --max-time 5 \
  --retry 15 --retry-all-errors --retry-delay 1 "$base/health"
podman healthcheck run "$api" >/dev/null
curl --fail --silent --show-error --output /dev/null "$base/xrpc/com.atproto.server.describeServer"
headers="$(curl --fail --silent --show-error --head "$base/")"
grep -qi '^Content-Security-Policy:' <<< "$headers"
routes="$(podman exec "$api" cat /proc/net/route)"
if awk '$2 == "00000000" { found = 1 } END { exit !found }' <<< "$routes"; then
  echo "API container has a default route" >&2
  exit 1
fi
html="$(curl --fail --silent --show-error "$base/")"
[[ "$html" =~ (\/static\/_expo\/static\/js\/[^\"]+\.js)\" ]]
curl --fail --silent --show-error --output /dev/null "$base${BASH_REMATCH[1]}"
[[ "$(curl --silent --show-error --output /dev/null --write-out '%{http_code}' \
  --request POST "$base/internal/push/lease")" == 404 ]]
[[ "$(curl --silent --show-error --output /dev/null --write-out '%{http_code}' \
  "$base/admin")" == 404 ]]
[[ "$(curl --silent --show-error --output /dev/null --write-out '%{http_code}' \
  "$base/admin/ui/login")" == 404 ]]
[[ "$(curl --silent --show-error --output /dev/null --write-out '%{http_code}' \
  "$base/admin/moderation/reports")" == 404 ]]
[[ "$(podman run --rm --network "container:$edge" --entrypoint curl \
  "localhost/open-campus-server:$tag" --silent --show-error --output /dev/null \
  --write-out '%{http_code}' --request POST http://127.0.0.1:3000/internal/push/lease)" == 401 ]]
podman exec "$api" ffmpeg -version >/dev/null
podman exec "$api" ffprobe -version >/dev/null

# A relay without a configured token must start and reject its configuration.
if relay_output="$(podman run --rm --network none "localhost/open-campus-push-relay:$tag" 2>&1)"; then
  echo "push relay unexpectedly started without a token" >&2
  exit 1
fi
grep -qF 'invalid OPEN_CAMPUS_PUSH_WORKER_TOKEN' <<< "$relay_output"

podman run --rm --network none "localhost/open-campus-sync:$tag" --version >/dev/null
podman run --rm --network none "localhost/open-campus-sync:$tag" \
  --config /usr/share/doc/campus-sync/sources.example.toml \
  --db /var/lib/open-campus/open-campus.db \
  --blob-dir /var/lib/open-campus/blobs status --json >/dev/null
podman run --rm --network none "localhost/open-campus-sync:$tag" \
  repair-post-text --db /var/lib/open-campus/open-campus.db >/dev/null

echo "Open Campus image smoke checks passed"
