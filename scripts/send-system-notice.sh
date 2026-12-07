#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: send-system-notice.sh --title TITLE --body BODY --level info|warning [--url HTTPS_URL] [--recipient DID]...

Send a system notice notification via POST /admin/notifications/system.

Environment variables:
  OPEN_CAMPUS_ADMIN_TOKEN  Required admin bearer token.
  OPEN_CAMPUS_BASE_URL     Server base URL (default: http://127.0.0.1:3000).
                           The admin routes are private in production; run this
                           where the API is directly reachable, or use
                           `podman exec -i open-campus-api` as shown in the
                           deployment notes.

Options:
  --title TEXT             Notice title (required).
  --body TEXT              Notice body (required).
  --level info|warning     Notice severity level (required).
  --url HTTPS_URL          Optional https:// link attached to the notice.
  --recipient DID          Target recipient DID (repeatable). Omit to broadcast
                           to all active users.
  -h, --help               Show this help message.
EOF
}

TITLE=""
BODY=""
LEVEL=""
URL=""
HAS_TITLE=0
HAS_BODY=0
HAS_LEVEL=0
HAS_URL=0
RECIPIENTS=()

require_arg() {
  if [ "$#" -lt 2 ]; then
    echo "Error: $1 requires a value." >&2
    exit 1
  fi
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --title)
      require_arg "$@"
      TITLE="$2"
      HAS_TITLE=1
      shift 2
      ;;
    --title=*)
      TITLE="${1#*=}"
      HAS_TITLE=1
      shift
      ;;
    --body)
      require_arg "$@"
      BODY="$2"
      HAS_BODY=1
      shift 2
      ;;
    --body=*)
      BODY="${1#*=}"
      HAS_BODY=1
      shift
      ;;
    --level)
      require_arg "$@"
      LEVEL="$2"
      HAS_LEVEL=1
      shift 2
      ;;
    --level=*)
      LEVEL="${1#*=}"
      HAS_LEVEL=1
      shift
      ;;
    --url)
      require_arg "$@"
      URL="$2"
      HAS_URL=1
      shift 2
      ;;
    --url=*)
      URL="${1#*=}"
      HAS_URL=1
      shift
      ;;
    --recipient)
      require_arg "$@"
      RECIPIENTS+=("$2")
      shift 2
      ;;
    --recipient=*)
      RECIPIENTS+=("${1#*=}")
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Error: unknown argument: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

if [ -z "${OPEN_CAMPUS_ADMIN_TOKEN:-}" ]; then
  echo "Error: OPEN_CAMPUS_ADMIN_TOKEN is required." >&2
  exit 1
fi

case "$OPEN_CAMPUS_ADMIN_TOKEN" in
  *$'\n'*|*$'\r'*)
    echo "Error: OPEN_CAMPUS_ADMIN_TOKEN must not contain newlines." >&2
    exit 1
    ;;
esac

if [ "$HAS_TITLE" -ne 1 ] || [ -z "$TITLE" ]; then
  echo "Error: --title is required." >&2
  exit 1
fi

if [ "$HAS_BODY" -ne 1 ] || [ -z "$BODY" ]; then
  echo "Error: --body is required." >&2
  exit 1
fi

if [ "$HAS_LEVEL" -ne 1 ] || { [ "$LEVEL" != "info" ] && [ "$LEVEL" != "warning" ]; }; then
  echo "Error: --level must be 'info' or 'warning'." >&2
  exit 1
fi

if ! command -v curl >/dev/null 2>&1; then
  echo "Error: 'curl' is required." >&2
  exit 1
fi

build_payload() {
  if command -v python3 >/dev/null 2>&1; then
    python3 - "$TITLE" "$BODY" "$LEVEL" "$HAS_URL" "$URL" ${RECIPIENTS[@]+"${RECIPIENTS[@]}"} <<'PY'
import json
import sys

title = sys.argv[1]
body = sys.argv[2]
level = sys.argv[3]
has_url = sys.argv[4] == "1"
url = sys.argv[5]
recipients = sys.argv[6:]

payload = {
    "title": title,
    "body": body,
    "level": level,
}
if has_url:
    payload["url"] = url
if recipients:
    payload["recipients"] = recipients

print(json.dumps(payload, ensure_ascii=False))
PY
  elif command -v jq >/dev/null 2>&1; then
    local has_url_json="false"
    if [ "$HAS_URL" -eq 1 ]; then
      has_url_json="true"
    fi
    jq -cn \
      --arg title "$TITLE" \
      --arg body "$BODY" \
      --arg level "$LEVEL" \
      --arg url "$URL" \
      --argjson has_url "$has_url_json" \
      '{title: $title, body: $body, level: $level}
       + (if $has_url then {url: $url} else {} end)
       + (if ($ARGS.positional | length) > 0 then {recipients: $ARGS.positional} else {} end)' \
      --args ${RECIPIENTS[@]+"${RECIPIENTS[@]}"}
  else
    echo "Error: either 'python3' or 'jq' is required to build JSON safely." >&2
    exit 1
  fi
}

BASE_URL="${OPEN_CAMPUS_BASE_URL:-http://127.0.0.1:3000}"
BASE_URL="${BASE_URL%/}"
ENDPOINT="${BASE_URL}/admin/notifications/system"
PAYLOAD="$(build_payload)"

BODY_FILE="$(mktemp)"
cleanup() {
  rm -f "$BODY_FILE"
}
trap cleanup EXIT

HTTP_STATUS="$(
  curl --silent --show-error \
    --request POST \
    --url "$ENDPOINT" \
    --header "Content-Type: application/json" \
    --header "@-" \
    --data-raw "$PAYLOAD" \
    --output "$BODY_FILE" \
    --write-out '%{http_code}' \
    <<<"Authorization: Bearer ${OPEN_CAMPUS_ADMIN_TOKEN}"
)"

if [ -s "$BODY_FILE" ]; then
  cat "$BODY_FILE"
  printf '\n'
fi

if [ "$HTTP_STATUS" -lt 200 ] || [ "$HTTP_STATUS" -ge 300 ]; then
  echo "Error: request to ${ENDPOINT} failed with HTTP ${HTTP_STATUS}." >&2
  exit 1
fi
