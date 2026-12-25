#!/usr/bin/env bash
# Generates src-tauri/gen/android when the repository does not carry it. Run
# from the repository root, after `npm ci`.
set -euo pipefail

test -d src-tauri/gen/android && exit 0
npx --no-install tauri android init --ci
# The generated project has Tauri's logo; put the app's icon over it, if any.
if [ -d src-tauri/icons/android ]; then
  RES=src-tauri/gen/android/app/src/main/res
  cp -r src-tauri/icons/android/. "$RES/"
  # Tauri's own drawables would be left unused beside the app's.
  if [ -f "$RES/mipmap-anydpi-v26/ic_launcher.xml" ]; then
    rm -f "$RES/drawable/ic_launcher_background.xml" "$RES/drawable-v24/ic_launcher_foreground.xml"
  fi
fi
