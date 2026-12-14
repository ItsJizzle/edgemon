#!/usr/bin/env bash
# Usage: ./scripts/build.sh
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"

# A Mac needs no distrobox, only Rust (installed with rustup).
if [ "$(uname)" = Darwin ]; then
  cd "$root"
  PATH="$HOME/.cargo/bin:$PATH" cargo build --release -p edgemon-native
  echo "Built. Start it with: ./scripts/run.sh native"
  exit
fi

# Started from another distrobox (such as the one Claude runs in)? Hop out to Bazzite.
if [ -f /run/.containerenv ] && ! grep -qx 'name="edgemon"' /run/.containerenv; then
  exec distrobox-host-exec "$root/scripts/build.sh" "$@"
fi

# The compilers live in the distrobox, so step into it if we are not there.
if [ ! -f /run/.containerenv ]; then
  exec distrobox enter edgemon -- "$root/scripts/build.sh" "$@"
fi

cd "$root"
cargo build --release -p edgemon-native

echo "Built. Start it with: ./scripts/run.sh native"
