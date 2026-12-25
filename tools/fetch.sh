#!/usr/bin/env bash
# fetch.sh <file> <url> <sha256>: downloads a source archive for a port. One server that does not
# answer, or that sends a page instead of the file, must not end a build: it tries several times,
# and also mirrors if it knows some. Only the right file counts.
set -euo pipefail

[ $# = 3 ] || { echo "usage: tools/fetch.sh <file> <url> <sha256>" >&2; exit 2; }
file="$1"
addresses=("$2")
name="${2##*/}"
xorg="https://xorg.freedesktop.org/archive/individual/"
case "$2" in
  "$xorg"*) addresses+=("https://www.x.org/releases/individual/${2#"$xorg"}") ;;
  https://ftp.gnu.org/gnu/*) addresses+=("https://ftpmirror.gnu.org/gnu/${2#https://ftp.gnu.org/gnu/}") ;;
  */freetype/"$name") addresses+=("https://downloads.sourceforge.net/project/freetype/freetype2/$(echo "$name" | tr -dc '0-9.' | sed 's/\.*$//')/$name") ;;
esac

for round in 1 2 3; do
  for address in "${addresses[@]}"; do
    # At least 1 kB/s for 30 s, so that a stuck connection ends too.
    if ! curl -fsSL --connect-timeout 20 --speed-limit 1000 --speed-time 30 -o "$file" "$address"; then
      echo "No answer from $address (try $round of 3)" >&2
    elif [ "$(shasum -a 256 "$file" | cut -d' ' -f1)" = "$3" ]; then
      exit 0
    else
      echo "Not the right file from $address (try $round of 3): $(wc -c < "$file") bytes" >&2
    fi
  done
  [ "$round" = 3 ] || sleep $((round * 10))
done
exit 1
