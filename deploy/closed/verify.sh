#!/usr/bin/env bash
# Verify the closed deployment's egress boundary. This does not start services.
set -euo pipefail

dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
units=("$dir/systemd/open-campus.service" "$dir/systemd/campus-sync.service" "$dir/systemd/open-campus-edge.service")

if ! command -v systemd-analyze >/dev/null 2>&1; then
  echo "error: systemd-analyze is required" >&2
  exit 1
fi

echo "==> systemd unit syntax"
systemd-analyze verify "${units[@]}"

echo "==> open-campus egress policy"
grep -q '^IPAddressDeny=any$' "$dir/systemd/open-campus.service"
grep -q '^IPAddressAllow=localhost$' "$dir/systemd/open-campus.service"
if ! grep -q '^Environment=OPEN_CAMPUS_HOST=127.0.0.1$' "$dir/systemd/open-campus.service"; then
  echo "error: open-campus must bind to loopback" >&2
  exit 1
fi

echo "==> shared secret configuration"
grep -q '^EnvironmentFile=/etc/open-campus/server.env$' "$dir/systemd/open-campus.service"
grep -q '^EnvironmentFile=/etc/open-campus/server.env$' "$dir/systemd/campus-sync.service"
if ! grep -q '^OPEN_CAMPUS_KEY_SECRET=' "$dir/server.env.example" ||
  ! grep -q '^OPEN_CAMPUS_JWT_SECRET=' "$dir/server.env.example"; then
  echo "error: server.env.example must define both secret variables" >&2
  exit 1
fi

echo "==> campus-sync is the sole egress unit"
if grep -qE '^IPAddress(Deny|Allow)=' "$dir/systemd/campus-sync.service"; then
  echo "error: campus-sync must not inherit open-campus's egress restrictions" >&2
  exit 1
fi

echo "==> edge accepts public ingress (no bidirectional IP filter)"
if grep -qE '^IPAddress(Deny|Allow)=' "$dir/systemd/open-campus-edge.service"; then
  echo "error: edge must not use IPAddressDeny; it would block public ingress" >&2
  exit 1
fi

echo "==> nginx edge binds only the loopback API"
grep -q 'proxy_pass http://127.0.0.1:3000;' "$dir/nginx.conf"
grep -q 'location /.well-known/' "$dir/nginx.conf"

echo "==> nftables syntax"
if command -v nft >/dev/null 2>&1; then
  nft -c -f "$dir/nftables-open-campus.nft"
  nft -c -f "$dir/nftables-open-campus-edge.nft"
  echo "nftables check passed"
else
  echo "SKIP: nft is not installed; systemd IPAddressDeny enforces the API boundary"
fi

echo
echo "closed deployment verification passed"
