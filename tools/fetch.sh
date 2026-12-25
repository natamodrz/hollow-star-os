#!/usr/bin/env bash
# fetch.sh <file> <url>: downloads a source archive for a port. One server that does not answer
# must not end a build, so it tries several times, and also a mirror if it knows one. The caller
# checks the SHA-256.
set -euo pipefail

[ $# = 2 ] || { echo "usage: tools/fetch.sh <file> <url>" >&2; exit 2; }
file="$1"
addresses=("$2")
xorg="https://xorg.freedesktop.org/archive/individual/"
case "$2" in
  "$xorg"*) addresses+=("https://www.x.org/releases/individual/${2#"$xorg"}") ;;
esac

for round in 1 2 3; do
  for address in "${addresses[@]}"; do
    # At least 1 kB/s for 30 s, so that a stuck connection ends too.
    if curl -fsSL --connect-timeout 20 --speed-limit 1000 --speed-time 30 -o "$file" "$address"; then
      exit 0
    fi
    echo "No answer from $address (try $round of 3)" >&2
  done
  [ "$round" = 3 ] || sleep $((round * 10))
done
exit 1
