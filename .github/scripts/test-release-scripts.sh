#!/usr/bin/env bash
# Runs the release's collecting, signing check and feed writing on made-up
# packages with a throwaway key. Publishes nothing.
# Needs `npm ci` to have run at the repository root, and jq.
set -euo pipefail

HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
export RELEASE_VERSION=1.2.3 REPO=owner/repo NOTES="- a note"
PIN=4730aced9c97ba3b4e5dd01dee732f2521365698e46ccaddfc97531039142005
APPIMAGE_NAME=Sweep_1.2.3_amd64.AppImage
APK_NAME=Sweep-1.2.3-android-arm64.apk

mkdir -p "$WORK/in/linux-artifacts" "$WORK/in/android-artifacts"
for f in "linux-artifacts/$APPIMAGE_NAME" linux-artifacts/Sweep_1.2.3_amd64.deb \
  "android-artifacts/$APK_NAME"; do
  echo "$f" >"$WORK/in/$f"
done
"$HERE/collect-release.sh" "$WORK/in" "$WORK/out"
(cd "$WORK/out" && sha256sum "$APK_NAME" >"$APK_NAME.sha256")

# A folder laid out like the repository, for the scripts that run from its root.
mkdir -p "$WORK/repo/src-tauri"
ln -s "$ROOT/node_modules" "$WORK/repo/node_modules"
cd "$WORK/repo"

npx --no-install tauri signer generate --ci -p "" -w "$WORK/key" >/dev/null
printf '{"plugins":{"updater":{"pubkey":"%s"}}}' "$(cat "$WORK/key.pub")" >src-tauri/tauri.conf.json
FILES=("$WORK/out/$APPIMAGE_NAME" "$WORK/out/$APK_NAME")
for file in "${FILES[@]}"; do
  TAURI_SIGNING_PRIVATE_KEY="$(cat "$WORK/key")" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="" \
    npx --no-install tauri signer sign --app-version "$RELEASE_VERSION" "$file" >/dev/null
done
node "$HERE/verify-signature.mjs" src-tauri/tauri.conf.json "${FILES[@]}"
node "$HERE/make-feed.mjs" "$WORK/out" "$WORK/latest.json"
jq -e '.version == "1.2.3" and (.platforms | keys) == ["android-aarch64", "linux-x86_64"]
  and (.platforms["android-aarch64"].sha256 | length) == 64
  and (.platforms["android-aarch64"].url
    == "https://github.com/owner/repo/releases/download/sweep-v1.2.3/Sweep-1.2.3-android-arm64.apk")' \
  "$WORK/latest.json" >/dev/null

echo tampered >>"${FILES[0]}"
if node "$HERE/verify-signature.mjs" src-tauri/tauri.conf.json "${FILES[0]}" 2>/dev/null; then
  echo "A tampered file passed" >&2
  exit 1
fi

# The whole signing script, with made-up Android tools: apksigner reports the
# certificate in FAKE_CERT.
TOOLS="$WORK/sdk/build-tools/36.0.0"
mkdir -p "$TOOLS"
cat >"$TOOLS/zipalign" <<'SH'
#!/usr/bin/env bash
cp "${@: -2:1}" "${@: -1}"
SH
cat >"$TOOLS/apksigner" <<'SH'
#!/usr/bin/env bash
case "$*" in
  sign*) out=; while [ $# -gt 1 ]; do [ "$1" = --out ] && out=$2; shift; done
    { cat "$1"; echo signed; } >"$out" ;;
  *--print-certs*) echo "Signer #1 certificate SHA-256 digest: $FAKE_CERT" ;;
esac
SH
cat >"$TOOLS/aapt2" <<'SH'
#!/usr/bin/env bash
echo "package: name='space.vortexmc.sweep' versionCode='1' versionName='$RELEASE_VERSION'"
SH
chmod +x "$TOOLS"/*

sign_with_cert() {
  rm -rf "$WORK/sign"
  cp -r "$WORK/out" "$WORK/sign"
  rm -f "$WORK/sign"/*.sig
  FAKE_CERT=$1 ANDROID_HOME="$WORK/sdk" GITHUB_STEP_SUMMARY='' \
    TAURI_SIGNING_PRIVATE_KEY="$(cat "$WORK/key")" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="" \
    ANDROID_KEYSTORE_BASE64=eA== ANDROID_KEYSTORE_PASSWORD=x ANDROID_KEY_ALIAS=x \
    ANDROID_KEY_PASSWORD=x "$HERE/sign-release.sh" "$WORK/sign"
}
sign_with_cert "$PIN" >/dev/null
if sign_with_cert "$(printf '0%.0s' {1..64})" >/dev/null 2>"$WORK/refusal"; then
  echo "An APK with another certificate was signed" >&2
  exit 1
fi
grep -q "Refusing to sign: the APK certificate" "$WORK/refusal"
# Nothing was changed or signed.
cmp "$WORK/out/$APK_NAME" "$WORK/sign/$APK_NAME"
test -z "$(find "$WORK/sign" -name '*.sig')"

test "$(node "$HERE/next-version.mjs" 0.1.0 "")" = 0.1.0
test "$(node "$HERE/next-version.mjs" 0.1.0 "" refs/tags/other-v9.9.9)" = 0.1.0
test "$(node "$HERE/next-version.mjs" 0.1.0 0.1.4 refs/tags/sweep-v0.1.5)" = 0.1.6

# push-feed.sh creates the feed branch when there is none, then adds to it. The
# remote is a local folder here; ssh is never used.
git init -q --bare "$WORK/remote.git"
printf '[url "%s"]\n\tinsteadOf = git@github.com:owner/repo.git\n' "$WORK/remote.git" >"$WORK/gitconfig"
push_feed() {
  RELEASE_VERSION=$1 GIT_CONFIG_GLOBAL="$WORK/gitconfig" GITHUB_REPOSITORY=owner/repo \
    FEED_DEPLOY_KEY=unused "$HERE/push-feed.sh" "$2"
}
push_feed 1.2.3 "$WORK/latest.json" >/dev/null
jq '.version = "1.2.4"' "$WORK/latest.json" >"$WORK/next.json"
push_feed 1.2.4 "$WORK/next.json" >/dev/null
test "$(git -C "$WORK/remote.git" show feed:latest.json | jq -r .version)" = 1.2.4
test "$(git -C "$WORK/remote.git" rev-list --count feed)" = 2

# The config check accepts the release settings and refuses another key.
jq -n --arg key "$(sed -n 's/^PUBKEY=//p' "$HERE/check-config.sh")" \
  --arg feed "$(sed -n 's/^FEED=//p' "$HERE/check-config.sh")" \
  '{productName: "Sweep", identifier: "space.vortexmc.sweep", version: "0.1.0",
    plugins: {updater: {pubkey: $key, endpoints: [$feed]}}}' >"$WORK/app.json"
"$HERE/check-config.sh" "$WORK/app.json" >/dev/null
jq '.plugins.updater.pubkey = "x"' "$WORK/app.json" >"$WORK/bad.json"
if "$HERE/check-config.sh" "$WORK/bad.json" >/dev/null 2>&1; then
  echo "Another updater key passed" >&2
  exit 1
fi
echo "Release scripts OK"
