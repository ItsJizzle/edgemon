#!/usr/bin/env bash
# Usage: ./scripts/build.sh [native|tauri]   (no word means both)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"

# Started from another distrobox (such as the one Claude runs in)? Hop out to Bazzite.
if [ -f /run/.containerenv ] && ! grep -qx 'name="edgemon"' /run/.containerenv; then
  exec distrobox-host-exec "$root/scripts/build.sh" "$@"
fi

# The compilers live in the distrobox, so step into it if we are not there.
if [ ! -f /run/.containerenv ]; then
  exec distrobox enter edgemon -- "$root/scripts/build.sh" "$@"
fi

cd "$root"
which="${1:-both}"

if [ "$which" = native ] || [ "$which" = both ]; then
  cargo build --release -p edgemon-native
fi
if [ "$which" = tauri ] || [ "$which" = both ]; then
  (cd app-tauri && npm install && npm run tauri build -- --no-bundle)
fi

echo "Built. Start one with: ./scripts/run.sh native   (or tauri)"
