#!/usr/bin/env bash
# Signs the update in a release that GitHub Actions has built. There is no private key there, and there
# must never be one. Update refuses a release until this was done.
#
#   tools/sign-release.sh <version>             downloads and checks it, and signs target/signed/<version>/sums
#   tools/sign-release.sh <version> --publish   the same, then puts the signed list into the release
#
# Needs `gh` and the private key of tools/sign.py. It trusts what GitHub built, but only from a commit
# that is on `testing` or `main` of this computer.
set -euo pipefail
cd "$(dirname "$0")/.."

fail() { echo "sign-release: $*" >&2; exit 1; }

version="${1:-}"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { sed -n '2,10s/^# \{0,1\}//p' "$0"; exit 1; }
case "${2:-}" in "" | --publish) ;; *) fail "unknown option $2" ;; esac
python3 tools/sign.py find > /dev/null || fail "this computer has no private key (tools/sign.py keygen)"

tag="v$version"
commit="$(gh api "repos/{owner}/{repo}/commits/$tag" --jq .sha)" || fail "there is no release $tag"
known=
for branch in testing main; do
  git merge-base --is-ancestor "$commit" "refs/heads/$branch" 2> /dev/null && known="$branch"
done
[ -n "$known" ] || fail "$commit is not on testing or main of this computer: look at it, then pull"

folder="target/signed/$version"
rm -rf "$folder"
mkdir -p "$folder"
gh release download "$tag" --dir "$folder" --pattern version --pattern sums --pattern SHA256SUMS \
  --pattern grub.cfg --pattern 'kernel-*.elf' --pattern '*.hspkg'
cd "$folder"
[ "$(cat version)" = "$version" ] || fail "the file version says $(cat version)"
grep -v '^signature=' sums > unsigned
shasum -a 256 -c unsigned > /dev/null || fail "the files do not fit to sums"
# Without it, somebody could offer this release as a newer one later.
grep -q '  version$' unsigned || fail "sums does not have the file version"
mv unsigned sums
cd - > /dev/null
python3 tools/sign.py sums "$folder/sums"
python3 tools/sign.py verify "$folder/sums"
# The list for people has the digest of `sums` too.
digest="$(shasum -a 256 "$folder/sums" | cut -d' ' -f1)"
sed "s/^[0-9a-f]*\(  *\)sums\$/$digest\1sums/" "$folder/SHA256SUMS" > "$folder/new"
mv "$folder/new" "$folder/SHA256SUMS"

if [ "${2:-}" = --publish ]; then
  gh release upload "$tag" "$folder/sums" "$folder/SHA256SUMS" --clobber
  echo "$tag is signed."
else
  echo "Signed, not published yet. If everything is right: tools/sign-release.sh $version --publish"
fi
