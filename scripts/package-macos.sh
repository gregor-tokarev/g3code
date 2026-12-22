#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export VERSION="${VERSION:-$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)}"
DIST_DIR="${DIST_DIR:-$PWD/dist}"
SIGN_IDENTITY="${SIGN_IDENTITY:--}"
app="$DIST_DIR/G3 Code.app"
base="$DIST_DIR/G3-Code-$VERSION-macos-arm64"
zip="$base.app.zip"
dmg="$base.dmg"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
codesign --verify --deep --strict "$app"
rm -f "$zip" "$dmg"

notarize() {
    xcrun notarytool submit "$1" --wait --apple-id "$APPLE_ID" \
        --password "$APPLE_APP_SPECIFIC_PASSWORD" --team-id "$APPLE_TEAM_ID" \
        --output-format plist > "$tmp/result.plist"
    if [[ "$(plutil -extract status raw "$tmp/result.plist")" != Accepted ]]; then
        plutil -p "$tmp/result.plist" >&2
        exit 1
    fi
    if [[ $# -eq 2 ]]; then
        scripts/stapler.sh staple "$2"
        scripts/stapler.sh validate "$2"
    fi
}

if [[ "$SIGN_IDENTITY" != - ]]; then
    : "${APPLE_ID:?}" "${APPLE_APP_SPECIFIC_PASSWORD:?}" "${APPLE_TEAM_ID:?}"
    codesign -dv --verbose=4 "$app" 2>&1 | grep -Fx "TeamIdentifier=$APPLE_TEAM_ID"
    ditto -c -k --sequesterRsrc --keepParent "$app" "$tmp/submit.zip"
    notarize "$tmp/submit.zip" "$app"
    spctl --assess --type execute --verbose "$app"
fi
ditto -c -k --sequesterRsrc --keepParent "$app" "$zip"
mkdir "$tmp/image"
ditto "$app" "$tmp/image/G3 Code.app"
ln -s /Applications "$tmp/image/Applications"
# A direct compressed create on APFS can produce out-of-order blkx entries.
hdiutil create -fs HFS+ -format UDRW -volname "G3 Code" -srcfolder "$tmp/image" "$tmp/rw.dmg"
hdiutil convert "$tmp/rw.dmg" -format UDZO -o "$dmg"
if [[ "$SIGN_IDENTITY" != - ]]; then
    codesign --force --timestamp --sign "$SIGN_IDENTITY" "$dmg"
    notarize "$dmg" "$dmg"
    codesign --verify --strict "$dmg"
    spctl --assess --type open --context context:primary-signature --verbose "$dmg"
fi
hdiutil verify "$dmg"
mkdir -p "$tmp/tar"
cp -p "$app/Contents/MacOS/g3code" "$app/Contents/MacOS/g3-server" "$tmp/tar/"
# The app's main executable is sealed against its Info.plist. Give the
# standalone copy its own signature without changing the signed app.
sign=(--force --sign "$SIGN_IDENTITY" --identifier dev.g3code.cli)
if [[ "$SIGN_IDENTITY" != - ]]; then
    sign+=(--options runtime --timestamp --entitlements packaging/macos/entitlements.plist)
fi
codesign "${sign[@]}" "$tmp/tar/g3code"
for exe in g3code g3-server; do
    codesign --verify --strict "$tmp/tar/$exe"
    "$tmp/tar/$exe" --version
done
if [[ "$SIGN_IDENTITY" != - ]]; then
    # Standalone executables use online notarization tickets, with no stapling.
    ditto -c -k --sequesterRsrc "$tmp/tar" "$tmp/cli-submit.zip"
    notarize "$tmp/cli-submit.zip"
fi
for extra in "$app/Contents/Resources"/g3-server-*; do
    if [[ -f "$extra" ]]; then
        cp -p "$extra" "$tmp/tar/"
    fi
done
(cd "$tmp/tar" && COPYFILE_DISABLE=1 tar -czf "$DIST_DIR/g3code-$VERSION-macos-arm64.tar.gz" -- *)
scripts/write-update-manifest.sh "$zip" "$DIST_DIR/g3code-update-macos-arm64.json"
