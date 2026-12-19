#!/usr/bin/env bash
# Builds and tests on another computer, so that its disk fills up and not this one:
#   tools/remote.sh ./delta.sh build
#   tools/remote.sh tools/agent-check.sh --full
# Copies the working tree (without target/) there first and runs the command in the copy, which is
# only for this: changes made there are lost, except those of the lock files. Other clones on that computer stay as they are.
# The address is private, so it is in the local Git settings, never in a file of the project:
#   git config delta.remote user@host:folder
set -euo pipefail
cd "$(dirname "$0")/.."

remote="${DELTA_REMOTE:-$(git config delta.remote || true)}"
if [ -z "$remote" ] || [ "${remote#*:}" = "$remote" ] || [ -z "${remote#*:}" ]; then
  echo "Set the computer first: git config delta.remote user@host:folder" >&2
  exit 1
fi
host="${remote%%:*}" folder="${remote#*:}"

# shellcheck disable=SC2029
ssh -o ServerAliveInterval=15 "$host" "mkdir -p '$folder'"
rsync -a --delete --exclude target --exclude .DS_Store --exclude .claude ./ "$host:$folder/"
[ $# -gt 0 ] || exit 0
result=0
# shellcheck disable=SC2029
ssh -o ServerAliveInterval=15 "$host" "cd '$folder' && export PATH=\"\$HOME/.cargo/bin:\$PATH\" && $(printf '%q ' "$@")" || result=$?
# Cargo writes new versions into them.
for lock in Cargo.lock tools/deltafs/Cargo.lock; do
  rsync -a "$host:$folder/$lock" "$lock"
done
exit "$result"
