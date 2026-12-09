#!/usr/bin/env bash
# Enforce Open Campus frontend conventions across custom modules:
# 1. Single non-test file size <= 450 lines and <= 20,480 bytes.
# 2. Forbidden legacy patterns (ViewHeader, legacy ErrorMessage, raw fetch to /xrpc/, deprecated Button variant).
# 3. No bare/Chinese source strings outside explicitly allowlisted data constants.
set -euo pipefail

report_only=0
declare -a custom_targets=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --report)
      report_only=1
      shift
      ;;
    -*)
      echo "Usage: $0 [--report] [relative-path ...]" >&2
      exit 2
      ;;
    *)
      custom_targets+=("$1")
      shift
      ;;
  esac
done

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
app="$root/social-app"

if [[ ! -d "$app/src" ]]; then
  echo "error: social-app submodule is not initialized" >&2
  exit 1
fi

node - "$app" "$report_only" "${custom_targets[@]}" <<'EOF'
const fs = require('node:fs')
const path = require('node:path')

const appDir = process.argv[2]
const reportOnly = process.argv[3] === '1'
const customTargets = process.argv.slice(4)

const MAX_LINES = 450
const MAX_BYTES = 20480

const DEFAULT_TARGETS = [
  'src/features/shared',
  'src/features/invites',
  'src/features/legacyMigration',
  'src/features/polls',
  'src/features/contentFilters',
  'src/features/shareCard',
  'src/components/auth',
  'src/lib/campus-xrpc.ts',
]
const TARGET_PATHS = customTargets.length > 0 ? customTargets : DEFAULT_TARGETS

function isTestFile(rel) {
  return (
    /(^|\/)(__tests__|__fixtures__|fixtures)(\/|\.)/.test(rel) ||
    /\.(test|spec|stories)\.[jt]sx?$/.test(rel)
  )
}

function walk(entryRel, out) {
  const full = path.join(appDir, entryRel)
  if (!fs.existsSync(full)) return
  const stat = fs.statSync(full)
  if (stat.isFile()) {
    if (/\.[jt]sx?$/.test(entryRel) && !isTestFile(entryRel)) {
      out.push(entryRel)
    }
    return
  }
  if (!stat.isDirectory()) return
  for (const name of fs.readdirSync(full).sort()) {
    walk(path.posix.join(entryRel, name), out)
  }
}

const files = []
for (const target of TARGET_PATHS) {
  walk(target, files)
}

const violations = []

for (const rel of files) {
  const full = path.join(appDir, rel)
  const buf = fs.readFileSync(full)
  const text = buf.toString('utf8')
  const lines = text.split('\n')
  const lineCount = text.endsWith('\n') ? lines.length - 1 : lines.length

  if (lineCount > MAX_LINES || buf.length > MAX_BYTES) {
    violations.push(
      `${rel}: file exceeds size limit (${lineCount} lines / ${buf.length} bytes; max ${MAX_LINES} lines / ${MAX_BYTES} bytes)`,
    )
  }

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]
    const ln = i + 1

    if (/\bViewHeader\b/.test(line)) {
      violations.push(
        `${rel}:${ln}: legacy ViewHeader is forbidden; use Layout.Header.*`,
      )
    }

    if (/#\/view\/com\/util\/error\/ErrorMessage\b/.test(line)) {
      violations.push(
        `${rel}:${ln}: legacy ErrorMessage is forbidden; use Admonition type="error" + retry`,
      )
    }

    if (/\bfetch\s*\([^)]*\/xrpc\//.test(line)) {
      violations.push(
        `${rel}:${ln}: raw fetch('/xrpc/...') is forbidden; use campusXrpcFetch`,
      )
    }

    if (/\bvariant\s*=\s*(?:["'](?:solid|outline|ghost)["']|\{["'](?:solid|outline|ghost)["']\})/.test(line)) {
      violations.push(
        `${rel}:${ln}: deprecated Button variant prop is forbidden; use color instead`,
      )
    }

    if (/[\u4e00-\u9fff]/.test(line)) {
      const allowedPresetWords =
        rel.startsWith('src/features/contentFilters/') &&
        line.includes('PRESET_MUTED_WORDS')
      if (!allowedPresetWords) {
        violations.push(
          `${rel}:${ln}: CJK source string is forbidden outside allowlisted constants; use English source with Lingui macros`,
        )
      }
    }
  }
}

if (violations.length > 0) {
  for (const v of violations) {
    console.error(`convention-violation: ${v}`)
  }
  if (!reportOnly) {
    process.exit(1)
  }
} else {
  console.log(`frontend conventions check passed (${files.length} files)`)
}
EOF
