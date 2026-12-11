#!/usr/bin/env bash
# Verify the closed deployment's egress boundary. This does not start services.
set -euo pipefail

dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
units=("$dir/systemd/open-campus.service" "$dir/systemd/campus-sync.service" "$dir/systemd/open-campus-edge.service")
units+=("$dir/systemd/open-campus-push.service")

echo "==> systemd unit syntax"
for u in "${units[@]}"; do
  grep -q '^\[Unit\]$' "$u"
  grep -q '^\[Service\]$' "$u"
  grep -q '^\[Install\]$' "$u"
  grep -q '^ExecStart=' "$u"
done

if command -v systemd-analyze >/dev/null 2>&1; then
  if [[ -d /run/systemd ]] || [[ -w /run ]]; then
    systemd-analyze verify --man=no "${units[@]}"
  else
    echo "SKIP: /run/systemd is unavailable (container/sandbox); static unit checks passed"
  fi
else
  echo "SKIP: systemd-analyze is not installed; static unit checks passed"
fi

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

echo "==> campus-sync has its own egress policy"
if grep -qE '^IPAddress(Deny|Allow)=' "$dir/campus-sync.service" 2>/dev/null ||
  grep -qE '^IPAddress(Deny|Allow)=' "$dir/systemd/campus-sync.service"; then
  echo "error: campus-sync must not inherit open-campus's egress restrictions" >&2
  exit 1
fi

echo "==> edge accepts public ingress (no bidirectional IP filter)"
if grep -qE '^IPAddress(Deny|Allow)=' "$dir/systemd/open-campus-edge.service"; then
  echo "error: edge must not use IPAddressDeny; it would block public ingress" >&2
  exit 1
fi

echo "==> nginx edge binds only the loopback API and maps /static/"
grep -q 'proxy_pass http://127.0.0.1:3000;' "$dir/nginx.conf"
grep -q 'location /.well-known/' "$dir/nginx.conf"
grep -q 'location /static/' "$dir/nginx.conf"
grep -q 'location \^~ /internal/' "$dir/nginx.conf"
awk '
  {
    line = $0
    sub(/#.*/, "", line)
  }
  line ~ /^[[:space:]]*location[[:space:]]/ {
    in_loc = 1
    loc_line = line
    sub(/^[[:space:]]+/, "", loc_line)
    sub(/[[:space:]]*\{.*/, "", loc_line)
    sub(/[[:space:]]+$/, "", loc_line)
    body = line
    sub(/^[^\{]*\{/, "", body)
    if (line ~ /\}/) {
      sub(/\}.*/, "", body)
      in_loc = 0
    }
  }
  in_loc && line !~ /^[[:space:]]*location[[:space:]]/ {
    chunk = line
    if (chunk ~ /\}/) {
      sub(/\}.*/, "", chunk)
      in_loc = 0
    }
    body = body "\n" chunk
  }
  !in_loc && loc_line != "" {
    if (loc_line == "location = /admin" || loc_line == "location ^~ /admin/") {
      if (loc_line == "location = /admin") seen_exact = 1
      if (loc_line == "location ^~ /admin/") seen_prefix = 1
      if (body !~ /(^|[[:space:];])return[[:space:]]+404;/ || body ~ /proxy_pass/) {
        printf "error: %s must return 404 and must not contain proxy_pass\n", loc_line > "/dev/stderr"
        bad = 1
      }
    } else if (loc_line ~ /\/admin/) {
      printf "error: nginx.conf must not define extra /admin location (%s)\n", loc_line > "/dev/stderr"
      bad = 1
    }
    loc_line = ""
    body = ""
  }
  END {
    if (!seen_exact) {
      print "error: nginx.conf is missing `location = /admin { return 404; }`" > "/dev/stderr"
      bad = 1
    }
    if (!seen_prefix) {
      print "error: nginx.conf is missing `location ^~ /admin/ { return 404; }`" > "/dev/stderr"
      bad = 1
    }
    exit bad
  }
' "$dir/nginx.conf"
if grep -E 'proxy_pass ' "$dir/nginx.conf" | grep -vq 'http://127.0.0.1:3000;'; then
  echo "error: nginx.conf must not proxy to non-loopback upstreams" >&2
  exit 1
fi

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
