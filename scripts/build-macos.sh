#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION="${VERSION:-$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)}"
PROFILE="${PROFILE:-dist}"
SIGN_IDENTITY="${SIGN_IDENTITY:--}"
app="${DIST_DIR:-$PWD/dist}/G3 Code.app"
bin="${CARGO_TARGET_DIR:-target}/$PROFILE"
cargo build --locked --profile "$PROFILE" --workspace --bins
rm -rf "$app"
mkdir -p "$app/Contents/"{MacOS,Resources}
for exe in g3code g3-server; do
    lipo "$bin/$exe" -verify_arch arm64
    install -m755 "$bin/$exe" "$app/Contents/MacOS/$exe"
done
EXTRA_SERVERS_DIR="${EXTRA_SERVERS_DIR:-$PWD/extra-servers}"
if [[ -d "$EXTRA_SERVERS_DIR" ]]; then
    for extra in "$EXTRA_SERVERS_DIR"/g3-server-*; do
        if [[ -f "$extra" ]]; then
            # Keep cross-platform SSH server payloads non-executable in Resources
            # so codesign and Apple notarization seal them as data resources.
            install -m644 "$extra" "$app/Contents/Resources/$(basename "$extra")"
        fi
    done
fi
packaging/macos/make-icns.sh "$app/Contents/Resources/AppIcon.icns"
sed -e "s/__VERSION__/${VERSION%%[-+]*}/g" -e "s/__BUILD_VERSION__/${BUILD_VERSION:-${VERSION%%[-+]*}}/g" \
    packaging/macos/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
sign=(--force --sign "$SIGN_IDENTITY")
if [[ "$SIGN_IDENTITY" != - ]]; then
    sign+=(--options runtime --timestamp --entitlements packaging/macos/entitlements.plist)
fi
for path in "$app/Contents/MacOS/"{g3-server,g3code} "$app"; do
    codesign "${sign[@]}" "$path"
done
codesign --verify --deep --strict --verbose=2 "$app"
