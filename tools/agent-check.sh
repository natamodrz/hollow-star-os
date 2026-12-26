#!/usr/bin/env bash
# Quick checks before a commit, for people and AI agents:
#   tools/agent-check.sh          formatting, rules of AGENTS.md, host unit tests
#   tools/agent-check.sh --full   the same, then ./delta.sh ci (both architectures in QEMU) and the images
# Exits with 1 when something must be fixed. Warnings do not stop it.
set -uo pipefail
cd "$(dirname "$0")/.."

failed=0
fail() { echo "FAIL  $*"; failed=1; }
warn() { echo "WARN  $*"; }
pass() { echo "ok    $*"; }

# Changed and new files compared with the last commit.
changed="$( (git diff --name-only HEAD; git ls-files --others --exclude-standard) | sort -u)"

if cargo fmt --all -- --check > /dev/null 2>&1; then
  pass "rustfmt"
else
  fail "rustfmt: run cargo fmt --all"
fi

# Every unsafe block needs a SAFETY comment in the 4 lines above it.
missing="$(echo "$changed" | grep '\.rs$' | while read -r file; do
  [ -f "$file" ] && python3 -I - "$file" <<'PY'
import re, sys
path = sys.argv[1]
lines = open(path, encoding="utf-8", errors="replace").read().splitlines()
for i, line in enumerate(lines):
    code = line.split("//")[0]
    if re.search(r"\bunsafe\s*\{", code):
        if not any("SAFETY:" in l for l in lines[max(0, i - 4):i + 1]):
            print(f"{path}:{i + 1}")
PY
done)"
if [ -n "$missing" ]; then
  fail "unsafe without // SAFETY: comment:"; echo "$missing" | sed 's/^/        /'
else
  pass "every changed unsafe block has a SAFETY comment"
fi

# The version goes up with every fix or feature.
code_changed="$(echo "$changed" | grep -E '\.(rs|c|h|sh|py|txt|toml)$' | grep -v '^docs/' || true)"
old="$(git show HEAD:Cargo.toml 2>/dev/null | grep -m1 '^version' || true)"
new="$(grep -m1 '^version' Cargo.toml)"
tools_new="$(grep -m1 '^version' tools/deltafs/Cargo.toml)"
if [ -n "$code_changed" ] && [ "$old" = "$new" ]; then
  warn "code changed but the version is still ${new#version = }: bump PATCH in Cargo.toml and tools/deltafs/Cargo.toml"
elif [ "$new" != "$tools_new" ]; then
  fail "Cargo.toml ($new) and tools/deltafs/Cargo.toml ($tools_new) differ"
else
  pass "version ${new#version = }"
fi

# Things that must never be committed.
if git ls-files | grep -q '^releases/'; then fail "releases/ is in Git; images stay under target/"; fi
if ! grep -qx 'first-prompt.txt' .gitignore; then fail "first-prompt.txt must be in .gitignore"; fi
private="$(echo "$changed" | while read -r file; do
  [ -f "$file" ] && grep -IlE '\b(192\.168|10\.[0-9]+|172\.(1[6-9]|2[0-9]|3[01]))\.[0-9]+\.[0-9]+\b' "$file"
done | grep -vE '^tools/(netboot|ipxe-server)\.py$' || true)"
[ -n "$private" ] && warn "addresses of a home network in: $(echo "$private" | tr '\n' ' ')- never commit a real server address"
bad="$(echo "$changed" | grep -iE '\.(ttf|otf|m4a|mp3|aml|dat)$|cookies\.txt' || true)"
[ -n "$bad" ] && fail "files that may not be committed (fonts, music, ACPI tables, cookies): $bad"
# Private keys of tools/sign.py, also those already in Git.
keys="$( (git ls-files; git ls-files --others --exclude-standard) | tr '\n' '\0' \
  | xargs -0 grep -IlE '^ed25519 [0-9a-f]{64}|BEGIN [A-Z ]*PRIVATE KEY' 2>/dev/null || true)"
[ -n "$keys" ] && { fail "private keys, which must never be in Git: $keys"; bad="$keys"; }
if [ -z "$bad" ] && ! git ls-files | grep -q '^releases/'; then pass "no forbidden files"; fi

# New folders belong in folder_structure.txt.
new_dirs="$(git ls-files --others --exclude-standard | grep -E '^(apps|drivers|userland|fs|hal|kernel|tools|compat-arm64)/' \
  | awk -F/ '{print $1"/"$2}' | sort -u)"
if [ -n "$new_dirs" ] && ! echo "$changed" | grep -qx folder_structure.txt; then
  warn "new files in $(echo "$new_dirs" | tr '\n' ' ')- is folder_structure.txt up to date?"
fi
if echo "$changed" | grep -qE '^(kernel|userland/delta-abi)/' && ! echo "$changed" | grep -qx docs/architecture.md; then
  warn "kernel or ABI changed: add an entry to docs/architecture.md"
fi

mkdir -p target
if ./delta.sh unit > target/agent-check-tests.log 2>&1; then
  pass "host unit tests (./delta.sh unit)"
else
  fail "host unit tests: see target/agent-check-tests.log"
fi

if [ "${1:-}" = "--full" ] && [ "$failed" = 0 ]; then
  if ./delta.sh ci > target/agent-check-ci.log 2>&1; then
    pass "./delta.sh ci (x86 and x86_64 in QEMU)"
  else
    fail "./delta.sh ci: see target/agent-check-ci.log"
  fi
  # GitHub makes the images after a push; their live disks and packages can fail on their own.
  if ./delta.sh update-folder > target/agent-check-images.log 2>&1; then
    pass "./delta.sh update-folder (live disks and files for updates)"
  else
    fail "./delta.sh update-folder: see target/agent-check-images.log"
  fi
fi

[ "$failed" = 0 ] && echo "All checks passed." || echo "Fix the FAIL lines above."
exit "$failed"
