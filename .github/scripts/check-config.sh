#!/usr/bin/env bash
# Fails if src-tauri/tauri.conf.json no longer matches what releases rely on: a
# different key or address would leave installed copies unable to update.
# Usage: .github/scripts/check-config.sh [tauri.conf.json]
set -euo pipefail

CONF=${1:-src-tauri/tauri.conf.json}
PUBKEY=dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDM3NTY0RjU0Q0ZDNDg1REIKUldUYmhjVFBWRTlXTjN0U0w4REMwWnU0Q3RpMlAxODRoQU5JOHNTK29vQUEyUmJZcWUra1VzYlcK
FEED=https://raw.githubusercontent.com/PABLO-EXT0/Sweep/refs/heads/feed/latest.json
check() {
  jq -e --arg pubkey "$PUBKEY" --arg feed "$FEED" "$1" "$CONF" >/dev/null || {
    echo "::error::$CONF: $2" >&2
    exit 1
  }
}
check '.productName == "Sweep"' 'productName must be Sweep'
check '.identifier == "space.vortexmc.sweep"' 'identifier must be space.vortexmc.sweep'
check '.version | test("^[0-9]+\\.[0-9]+\\.[0-9]+$")' 'version must be like 1.2.3'
check '.plugins.updater.pubkey == $pubkey' 'plugins.updater.pubkey is not the release key'
check '.plugins.updater.endpoints[0] == $feed' "plugins.updater.endpoints[0] must be $FEED"
echo "App config OK"
