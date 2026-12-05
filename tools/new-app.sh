#!/usr/bin/env bash
# Creates a new program from an example that builds in CI:
#   tools/new-app.sh <Name> [--c]
# Rust programs with a window come from apps/hello-window, C programs (--c) from apps/hello-c.
# The program lands in apps/<name>, joins the workspace and goes to /system/apps/<Name>.hsapp/exec
# on every disk image (apps/disk-apps.txt). See docs/guides/apps.md.
set -euo pipefail
cd "$(dirname "$0")/.."

name="${1:-}"
if ! [[ "$name" =~ ^[A-Z][A-Za-z0-9]{1,30}$ ]]; then
  echo "Usage: tools/new-app.sh <Name> [--c]   (Name: letters and digits, starting with a capital)" >&2
  exit 2
fi
# HelloWorld -> hello-world
package="$(echo "$name" | sed -E 's/([a-z0-9])([A-Z])/\1-\2/g' | tr '[:upper:]' '[:lower:]')"
dir="apps/$package"
if [ -e "$dir" ] || grep -q "^$package " apps/disk-apps.txt; then
  echo "$dir or the package $package already exists" >&2
  exit 1
fi

if [ "${2:-}" = "--c" ]; then
  example=apps/hello-c
  mkdir -p "$dir/src"
  sed "s/hello-c/$package/g; s/^description = .*/description = \"$name (C)\"/" \
    "$example/Cargo.toml" > "$dir/Cargo.toml"
  sed "s/hello\.c/$package.c/" "$example/build.rs" > "$dir/build.rs"
  sed "s/hello\.c/$package.c/" "$example/src/main.rs" > "$dir/src/main.rs"
  cat > "$dir/$package.c" <<C
#include <stdio.h>

int main(int argc, char **argv) {
    printf("Hello from $name! %d arguments.\\n", argc - 1);
    for (int i = 1; i < argc; i++) {
        printf("  %s\\n", argv[i]);
    }
    return 0;
}
C
else
  example=apps/hello-window
  mkdir -p "$dir/src"
  cp "$example/build.rs" "$dir/build.rs"
  sed "s/hello-window/$package/g; s/^description = .*/description = \"$name\"/" \
    "$example/Cargo.toml" > "$dir/Cargo.toml"
  sed "s/Hello Window/$name/g; s/\"Okno powitalne\"/\"$name\"/" \
    "$example/src/main.rs" | grep -v "tools/new-app.sh copies it\|explains it line by line" \
    > "$dir/src/main.rs"
  sed -i.bak "1,4s|^//! The smallest program with a window.*|//! $name.|" "$dir/src/main.rs"
  rm -f "$dir/src/main.rs.bak"
fi

# Joins the workspace after the example.
python3 - "$package" <<'PY'
import sys
package = sys.argv[1]
text = open("Cargo.toml").read()
anchor = '    "apps/hello-window",\n'
if anchor not in text:
    sys.exit("Cargo.toml: cannot find apps/hello-window in the members")
open("Cargo.toml", "w").write(text.replace(anchor, anchor + f'    "apps/{package}",\n', 1))
PY
echo "$package /system/apps/$name.hsapp/exec" >> apps/disk-apps.txt

echo "Created $dir ($package) -> /system/apps/$name.hsapp/exec"
echo "Next:"
echo "  1. Write the program in $dir."
echo "  2. ./delta.sh build, then tools/agent-check.sh"
echo "  3. Add $dir to folder_structure.txt; bump PATCH (Cargo.toml, tools/deltafs/Cargo.toml)."
echo "  4. Optional package: ./delta.sh pack $name.hspkg manifest.txt \\"
echo "       target/x86_64-unknown-none/release/$package=/user/apps/$name.hsapp/exec"
