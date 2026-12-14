#!/usr/bin/env bash
# Starts the AppImage on a screenless Wayland desktop (sway) and checks that it
# stays up, adds itself to the menu and quits. For GitHub's build.
set -euo pipefail

app="$(realpath "$1")"

# sway refuses to run as root, which is what GitHub's container is.
if [ "$(id -u)" = 0 ]; then
  id tester >/dev/null 2>&1 || useradd --create-home tester
  copy="$(mktemp -d)"
  cp "$app" "$copy/"
  chmod -R a+rX "$copy"
  exec runuser -u tester -- "$0" "$copy/$(basename "$app")"
fi
work="$(mktemp -d)"
export HOME="$work/home" XDG_RUNTIME_DIR="$work/run" APPIMAGE_EXTRACT_AND_RUN=1
mkdir -p "$HOME" "$XDG_RUNTIME_DIR"
chmod 700 "$XDG_RUNTIME_DIR"
trap 'kill $(jobs -p) 2>/dev/null || true' EXIT

WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman \
  sway -c /dev/null >"$work/sway.log" 2>&1 &
for _ in $(seq 50); do
  socket="$(find "$XDG_RUNTIME_DIR" -maxdepth 1 -type s -name 'wayland-*' | head -1)"
  [ -n "$socket" ] && break
  sleep 0.2
done
[ -n "$socket" ] || { echo "sway did not start"; cat "$work/sway.log"; exit 1; }
export WAYLAND_DISPLAY="${socket##*/}"

"$app" >"$work/app.log" 2>&1 &
pid=$!
sleep 8
echo '--- what the app said:'
cat "$work/app.log"
kill -0 "$pid" || { echo "the app stopped by itself"; exit 1; }

echo '--- menu entry:'
entry="$HOME/.local/share/applications/app.edgemon.Native.desktop"
cat "$entry"
grep -qxF "Exec=\"$app\"" "$entry"
test -s "$HOME/.local/share/icons/hicolor/512x512/apps/app.edgemon.Native.png"

"$app" --toggle
sleep 2
"$app" --toggle
sleep 2
kill -0 "$pid"
"$app" --quit
for _ in $(seq 25); do kill -0 "$pid" 2>/dev/null || break; sleep 0.2; done
! kill -0 "$pid" 2>/dev/null || { echo "the app did not quit"; exit 1; }
echo "AppImage check passed"
