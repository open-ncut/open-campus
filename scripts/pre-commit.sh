#!/usr/bin/env bash
# Git pre-commit 文件大小门禁：单文件超过 5,000 tokens（按 字节数 ÷ 4 ≈ 20,000 B 估算）拒绝提交。
# 跳过 lockfile、二进制静态资源、自动生成目录/构建产物，以及 social-app 内既有的上游 Bluesky 文件（新増文件仍受检）。
set -euo pipefail

MAX_TOKENS=5000
MAX_BYTES=$((MAX_TOKENS * 4))

should_skip() {
  local path="$1" status="$2"
  local base="${path##*/}"
  local ext=""
  if [[ "$base" == *.* ]]; then
    ext=".${base##*.}"
    ext="${ext,,}"
  fi

  case "$base" in
    Cargo.lock|pnpm-lock.yaml|package-lock.json|yarn.lock|go.sum|SHA256SUMS|skills-lock.json|\
    messages.po|messages.js|messages.mjs|lexicons.json|oxlint-suppressions.json)
      return 0
      ;;
  esac

  case "$ext" in
    .png|.jpg|.jpeg|.gif|.webp|.avif|.ico|.icns|.svg|\
    .ttf|.otf|.woff|.woff2|\
    .aiff|.mp3|.mp4|.mov|.wav|\
    .pdf|.pem|.zip|.tar|.gz|.br|.wasm|.bin|.car|.sqlite|.db|\
    .snap)
      return 0
      ;;
  esac

  case "$base" in
    *.min.js|*.min.css|*.bundle.js|*.generated.*)
      return 0
      ;;
  esac

  case "/$path" in
    */dist/*|*/build/*|*/web-build/*|*/node_modules/*|*/target/*|*/locales/*|*/__snapshots__/*)
      return 0
      ;;
  esac

  case "$path" in
    social-app/lexicons/*|social-app/assets/nano-icons/symbols/*|social-app/patches/*)
      return 0
      ;;
  esac

  # social-app 内仅对 Open Campus 自研模块及一切新增文件（A）强制检查，不动既有上游大文件。
  if [[ "$path" == social-app/* && "$status" != "A" ]]; then
    case "$path" in
      social-app/scripts/post-web-build.js|\
      social-app/src/features/shared/*|\
      social-app/src/features/invites/*|\
      social-app/src/features/legacyMigration/*|\
      social-app/src/features/polls/*|\
      social-app/src/features/contentFilters/*|\
      social-app/src/features/shareCard/*|\
      social-app/src/components/auth/*|\
      social-app/src/components/MirrorBadge*|\
      social-app/src/lib/campus-xrpc*|\
      social-app/src/lib/media/localAsset*|\
      social-app/src/lib/media/blobAuth*|\
      social-app/src/lib/routes/auth-gate*|\
      social-app/src/lib/translation/*|\
      social-app/src/alf/accent*|\
      social-app/src/env/openCampusClosed*)
        return 1
        ;;
      *)
        return 0
        ;;
    esac
  fi

  return 1
}

declare -a violations=()

while IFS= read -r -d '' status_raw && IFS= read -r -d '' file; do
  status="${status_raw:0:1}"
  if [[ "$status" == "R" || "$status" == "C" ]]; then
    IFS= read -r -d '' new_file
    file="$new_file"
  fi

  if should_skip "$file" "$status"; then
    continue
  fi

  # 跳过符号链接（mode 120000）与子模块（mode 160000）
  mode="$(git ls-files --stage -- "$file" | awk 'NR==1 {print $1}')"
  if [[ "$mode" == "120000" || "$mode" == "160000" ]]; then
    continue
  fi

  bytes="$(git cat-file -s ":$file" 2>/dev/null || echo 0)"
  if (( bytes > MAX_BYTES )); then
    head_bytes=0
    if [[ "$status" != "A" ]]; then
      head_bytes="$(git cat-file -s "HEAD:$file" 2>/dev/null || echo 0)"
    fi
    if (( head_bytes > MAX_BYTES )); then
      allow_ceiling="$head_bytes"
      # 既有超标集成测试允许少量 schema/导入重命名波动，但禁止继续堆叠新用例。
      if [[ "/$file" == */tests/*.rs ]]; then
        allow_ceiling=$((head_bytes + 512))
      fi
      if (( bytes <= allow_ceiling )); then
        continue
      fi
    fi
    tokens=$(( (bytes + 3) / 4 ))
    if (( head_bytes > MAX_BYTES )); then
      violations+=("  - $file: ${bytes} B（约 ${tokens} tokens，较 HEAD ${head_bytes} B 继续膨胀）")
    else
      violations+=("  - $file: ${bytes} B（约 ${tokens} tokens）")
    fi
  fi
done < <(git diff --cached --name-status --diff-filter=ACMR -z)

if (( ${#violations[@]} > 0 )); then
  echo "error: 提交被 pre-commit 文件大小钩子拒绝（单文件上限 ${MAX_TOKENS} tokens / ${MAX_BYTES} B）：" >&2
  printf '%s\n' "${violations[@]}" >&2
  echo "请将超标文件按职责拆成几个小文件后再提交（参见 CONTRIBUTING.md）。" >&2
  exit 1
fi
