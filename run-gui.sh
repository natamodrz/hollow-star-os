#!/bin/bash
set -euo pipefail

# Builds Hollow Star OS and opens it in a QEMU window.
#
#   ./run-gui.sh               64-bit
#   ARCH=x86 ./run-gui.sh      32-bit
#   CPUS=4 ./run-gui.sh        number of CPUs (default 2)
#   PROFILE=debug ./run-gui.sh

cd "$(dirname "${BASH_SOURCE[0]}")"
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"

export ARCH="${ARCH:-x86_64}" PROFILE="${PROFILE:-release}" CPUS="${CPUS:-2}"
if [ "$(uname -s)" = "Darwin" ]; then
  # Interpolation keeps the picture smooth on Retina screens.
  export QEMU_DISPLAY="${QEMU_DISPLAY:-cocoa,zoom-to-fit=on,zoom-interpolation=on}"
else
  export QEMU_DISPLAY="${QEMU_DISPLAY:-default}"
fi

cat <<'EOF'
================================================================
  Hollow Star OS - okno graficzne QEMU (1024x600)
================================================================
  Kliknij w okno, żeby używać myszy. Ctrl+Alt+G ją uwalnia.
    Enter na pulpicie   menu Start
    Alt+Tab             następne okno (na Macu Option+Tab)
    Alt+F4              zamknij okno
    F1                  pomoc
  Koniec: zamknij okno QEMU albo naciśnij tu Ctrl+A, potem X.
  Pliki zostają w target/disk-<arch>.img.
================================================================
EOF

exec ./delta.sh run
