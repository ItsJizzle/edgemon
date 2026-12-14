#!/usr/bin/env bash
# Usage: ./scripts/run.sh native [--toggle | --dock left | --help ...]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"

# Started from another distrobox (such as the one Claude runs in)? Hop out to Bazzite.
if [ -f /run/.containerenv ] && ! grep -qx 'name="edgemon"' /run/.containerenv; then
  exec distrobox-host-exec "$root/scripts/run.sh" "$@"
fi

case "${1:-}" in
  native) app_id=app.edgemon.Native ;;
  *) echo "Usage: ./scripts/run.sh native [options]" >&2; exit 2 ;;
esac
variant="$1"
shift

binary="$root/target/release/edgemon-$variant"
if [ ! -x "$binary" ]; then
  echo "Not built yet. Run: ./scripts/build.sh" >&2
  exit 1
fi

# The rest is about Linux desktops.
if [ "$(uname)" = Darwin ]; then
  exec "$binary" "$@"
fi

# KDE only grants a global hotkey to an app that has a menu entry with this name.
entries="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$entries"
cat > "$entries/$app_id.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=EdgeMon ($variant)
Exec="$root/scripts/run.sh" $variant
Icon=$root/assets/icon.png
Categories=System;Monitor;
EOF

# Run directly on Bazzite if it has every library, otherwise inside the distrobox.
if [ ! -f /run/.containerenv ]; then
  missing="$(ldd "$binary" | grep 'not found' || true)"
  if [ -n "$missing" ]; then
    echo "Bazzite lacks some libraries, so running inside the distrobox:"
    echo "$missing"
    exec distrobox enter edgemon -- "$binary" "$@"
  fi
fi
exec "$binary" "$@"
