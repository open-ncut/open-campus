#!/usr/bin/env bash
# Rewrite deploy/closed/nginx.conf in place for rootless Podman edge containers:
#   - bind unprivileged port 8080 instead of 80
#   - proxy API routes to open-campus-api:3000 over the private bridge
#   - include internal push-relay and Resend mail-relay listeners
set -euo pipefail

conf="${1:-/etc/nginx/open-campus.conf}"
if [[ ! -f "$conf" ]]; then
  echo "error: nginx config not found: $conf" >&2
  exit 1
fi

sed -i \
  -e 's/listen 80;/listen 8080;/' \
  -e 's|proxy_pass http://127.0.0.1:3000;|proxy_pass http://open-campus-api:3000;|' \
  -e '/^http {/a\  include /etc/nginx/open-campus-relay.conf;' \
  -e '/^http {/a\  include /etc/nginx/open-campus-resend.conf;' \
  "$conf"

grep -q 'listen 8080;' "$conf"
! grep -q '127\.0\.0\.1:3000' "$conf"
grep -q 'proxy_pass http://open-campus-api:3000;' "$conf"
grep -q 'include /etc/nginx/open-campus-relay.conf;' "$conf"
grep -q 'include /etc/nginx/open-campus-resend.conf;' "$conf"
