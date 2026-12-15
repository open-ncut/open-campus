#!/usr/bin/env bash
# 本地离线生成 Open Campus 专用的 Expo Updates 代码签名密钥对（RSA-2048 + X.509 Code Signing 证书）。
# - 私钥默认写入 ~/.secrets/open-campus/ota-private-key.pem（权限 0600，切勿提交到仓库或上传服务器）
# - 公钥证书写入 open-campus/social-app/code-signing/open-campus-certificate.pem（随 APK 打包用于端上验签）
set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
OPEN_CAMPUS_ROOT="$(cd -- "$SCRIPT_DIR/../.." && pwd)"

KEY_PATH="${OPEN_CAMPUS_OTA_PRIVATE_KEY:-$HOME/.secrets/open-campus/ota-private-key.pem}"
CERT_PATH="${OPEN_CAMPUS_OTA_CERT:-$OPEN_CAMPUS_ROOT/social-app/code-signing/open-campus-certificate.pem}"
CN="${OPEN_CAMPUS_OTA_CN:-Open Campus OTA Code Signing}"
DAYS="${OPEN_CAMPUS_OTA_CERT_DAYS:-3650}"
FORCE=0

usage() {
  cat <<'EOF'
Usage: scripts/ota/generate-keys.sh [options]

Options:
  --key <path>    Private key output path (default: ~/.secrets/open-campus/ota-private-key.pem)
  --cert <path>   Public X.509 certificate path (default: social-app/code-signing/open-campus-certificate.pem)
  --cn <name>     Certificate Common Name (default: "Open Campus OTA Code Signing")
  --days <n>      Validity in days (default: 3650)
  --force         Overwrite existing key/certificate
  -h, --help      Show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --key)
      KEY_PATH="${2:?missing value for --key}"
      shift 2
      ;;
    --cert)
      CERT_PATH="${2:?missing value for --cert}"
      shift 2
      ;;
    --cn)
      CN="${2:?missing value for --cn}"
      shift 2
      ;;
    --days)
      DAYS="${2:?missing value for --days}"
      shift 2
      ;;
    --force)
      FORCE=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
done

if [ "$FORCE" -eq 0 ] && { [ -e "$KEY_PATH" ] || [ -e "$CERT_PATH" ]; }; then
  echo "error: 密钥或证书已存在（如需轮换请先备份再传 --force）：" >&2
  [ -e "$KEY_PATH" ] && echo "  private key: $KEY_PATH" >&2
  [ -e "$CERT_PATH" ] && echo "  certificate: $CERT_PATH" >&2
  exit 1
fi

mkdir -p "$(dirname "$KEY_PATH")" "$(dirname "$CERT_PATH")"
chmod 0700 "$(dirname "$KEY_PATH")"

TMP_CNF="$(mktemp)"
trap 'rm -f -- "$TMP_CNF"' EXIT

cat > "$TMP_CNF" <<EOF
[req]
distinguished_name = dn
x509_extensions = v3_codesign
prompt = no

[dn]
CN = ${CN}

[v3_codesign]
keyUsage = critical, digitalSignature
extendedKeyUsage = critical, codeSigning
EOF

umask 077
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out "$KEY_PATH" >/dev/null 2>&1
chmod 0600 "$KEY_PATH"

openssl req -new -x509 \
  -key "$KEY_PATH" \
  -out "$CERT_PATH" \
  -days "$DAYS" \
  -sha256 \
  -config "$TMP_CNF"
chmod 0644 "$CERT_PATH"

echo "==> Generated Open Campus OTA code-signing keypair:"
echo "    Private key (KEEP OFFLINE): $KEY_PATH"
echo "    Public cert (embed in APK): $CERT_PATH"
openssl x509 -in "$CERT_PATH" -noout -subject -dates -fingerprint -sha256
