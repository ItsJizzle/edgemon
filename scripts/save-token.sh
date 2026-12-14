#!/usr/bin/env bash
# Save the CoolerControl access token where EdgeMon looks for it, readable only
# by you. The token is not shown and does not go into your terminal history.
set -euo pipefail
file="$HOME/.config/edgemon/coolercontrol-token"
mkdir -p "$(dirname "$file")"
read -rsp "Paste the token (Ctrl+Shift+V), then press Enter: " token
echo
token="${token//[[:space:]]/}"
if [ -z "$token" ]; then
    echo "Nothing was pasted, so nothing was saved." >&2
    exit 1
fi
(umask 077; printf '%s\n' "$token" > "$file")
chmod 600 "$file"
echo "Saved (${#token} characters)."
