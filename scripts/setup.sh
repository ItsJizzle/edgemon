#!/usr/bin/env bash
# Puts the build tools in a distrobox called "edgemon". Nothing is layered on Bazzite.
set -euo pipefail

BOX=edgemon
root="$(cd "$(dirname "$0")/.." && pwd)"

# Started from another distrobox (such as the one Claude runs in)? Hop out to Bazzite.
if [ -f /run/.containerenv ] && ! grep -qx 'name="edgemon"' /run/.containerenv; then
  exec distrobox-host-exec "$root/scripts/setup.sh" "$@"
fi

if [ -f /run/.containerenv ]; then
  echo "Run this from a normal Bazzite terminal, not from inside the edgemon distrobox." >&2
  exit 1
fi

if ! distrobox list --no-color | awk -F'|' '{gsub(/ /, "", $2); print $2}' | grep -x "$BOX" >/dev/null; then
  distrobox create --yes --name "$BOX" \
    --image "registry.fedoraproject.org/fedora-toolbox:$(rpm -E %fedora)"
fi

distrobox enter "$BOX" -- sudo dnf install -y \
  git gh gcc rust cargo pkgconf-pkg-config nodejs npm \
  gtk3-devel webkit2gtk4.1-devel gtk-layer-shell-devel \
  wayland-devel libxkbcommon-devel openssl-devel librsvg2-devel

echo "Tools are ready. Next: ./scripts/build.sh"
