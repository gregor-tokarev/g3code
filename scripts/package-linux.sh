#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export VERSION="${VERSION:-$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)}"
DIST_DIR="${DIST_DIR:-$PWD/dist}"
PROFILE="${PROFILE:-dist}"
bin="${CARGO_TARGET_DIR:-target}/$PROFILE"
id=dev.g3code.Desktop
test "$(uname -m)" = x86_64
if [[ "${SKIP_BUILD:-0}" != 1 ]]; then
    cargo build --locked --profile "$PROFILE" --workspace --bins
fi
mkdir -p "$DIST_DIR"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
root="$tmp/root"
for exe in g3code g3-server; do
    install -Dm755 "$bin/$exe" "$root/usr/bin/$exe"
    max="$(readelf --version-info "$root/usr/bin/$exe" | grep -oE 'GLIBC_[0-9.]+' | sort -Vu | tail -1)"
    if dpkg --compare-versions "${max#GLIBC_}" gt 2.36; then
        echo "$exe requires $max. Build inside Debian Bookworm." >&2
        exit 1
    fi
    "$root/usr/bin/$exe" --version
done
desktop="usr/share/applications/$id.desktop"
icon="usr/share/icons/hicolor/512x512/apps/$id.png"
meta="usr/share/metainfo/$id.metainfo.xml"
install -Dm644 "packaging/linux/$id.desktop" "$root/$desktop"
desktop-file-validate "$root/$desktop"
install -Dm644 "packaging/linux/$id.metainfo.xml" "$root/$meta"
install -Dm644 LICENSE "$root/usr/share/licenses/g3code/LICENSE"
mkdir -p "$root/usr/lib/g3code"
EXTRA_SERVERS_DIR="${EXTRA_SERVERS_DIR:-$PWD/extra-servers}"
if [[ -d "$EXTRA_SERVERS_DIR" ]]; then
    for extra in "$EXTRA_SERVERS_DIR"/g3-server-*; do
        if [[ -f "$extra" ]]; then
            install -Dm644 "$extra" "$root/usr/lib/g3code/$(basename "$extra")"
        fi
    done
fi
mkdir -p "$(dirname "$root/$icon")"
rsvg-convert -w 512 -h 512 assets/icon.svg -o "$root/$icon"

# Use the pinned type-2 runtime and tool in extract mode on runners without FUSE.
fetch_tool() {
    curl --proto '=https' -fsSL --retry 3 -o "$tmp/$1" "https://github.com/AppImage/$2"
    echo "$3  $tmp/$1" | sha256sum --check
    chmod +x "$tmp/$1"
}
fetch_tool appimagetool appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
    ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
fetch_tool runtime type2-runtime/releases/download/20251108/runtime-x86_64 \
    2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
app="$tmp/AppDir"
cp -a "$root" "$app"
ln -s usr/bin/g3code "$app/AppRun"
ln -s "$desktop" "$app/$id.desktop"
ln -s "$icon" "$app/$id.png"
ln -s "$id.png" "$app/.DirIcon"
mkdir -p "$app/usr/lib"
for lib in libxkbcommon.so.0 libxkbcommon-x11.so.0; do
    cp -L "/usr/lib/x86_64-linux-gnu/$lib" "$app/usr/lib/"
done
patchelf --set-rpath '$ORIGIN/../lib' "$app/usr/bin/g3code"
image="$DIST_DIR/G3-Code-$VERSION-x86_64.AppImage"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=x86_64 "$tmp/appimagetool" --runtime-file "$tmp/runtime" "$app" "$image"
scripts/write-update-manifest.sh "$image" "$DIST_DIR/g3code-update-appimage.json"

tarball="$DIST_DIR/g3code-$VERSION-x86_64-linux.tar.gz"
mkdir "$tmp/g3code-$VERSION"
cp "$root/usr/bin/"* "$root/$desktop" "$root/$icon" "$root/$meta" LICENSE "$tmp/g3code-$VERSION/"
for extra in "$root/usr/lib/g3code"/g3-server-*; do
    if [[ -f "$extra" ]]; then
        cp "$extra" "$tmp/g3code-$VERSION/"
    fi
done
tar -czf "$tarball" --owner=0 --group=0 -C "$tmp" "g3code-$VERSION"
scripts/write-update-manifest.sh "$tarball" "$DIST_DIR/g3code-update-linux-x86_64.json"

# The updater uses the package marker only for the system executable.
mkdir -p "$root/usr/share/g3code" "$root/DEBIAN" "$tmp/debian"
echo debian > "$root/usr/share/g3code/package"
printf 'Source: g3code\n\nPackage: g3code\nArchitecture: any\n' > "$tmp/debian/control"
libraries="$(cd "$tmp" && dpkg-shlibdeps -O -e"$root/usr/bin/g3code" -e"$root/usr/bin/g3-server" | sed -n 's/^shlibs:Depends=//p')"
test -n "$libraries"
cat > "$root/DEBIAN/control" <<CONTROL
Package: g3code
Version: ${VERSION/-/~}
Architecture: amd64
Maintainer: Gregor Tokarev <gregor-tokarev@users.noreply.github.com>
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Depends: $libraries, libvulkan1, libgtk-3-0, desktop-file-utils
Recommends: mesa-vulkan-drivers
Section: devel
Priority: optional
Homepage: https://github.com/gregor-tokarev/g3code
Description: Native coding workspace and server
 Manage coding projects and conversations with G3 Code and its local server.
CONTROL
for hook in postinst postrm; do
    printf '#!/bin/sh\nupdate-desktop-database -q /usr/share/applications || :\n' > "$root/DEBIAN/$hook"
    chmod 755 "$root/DEBIAN/$hook"
done
deb="$DIST_DIR/g3code_${VERSION}_amd64.deb"
dpkg-deb --root-owner-group --build "$root" "$deb"
scripts/write-update-manifest.sh "$deb" "$DIST_DIR/g3code-update-debian.json"
rm -r "$root/DEBIAN"

echo rpm > "$root/usr/share/g3code/package"
rpm="$DIST_DIR/g3code-$VERSION-1.x86_64.rpm"
rpmbuild -bb --quiet --define "_topdir $tmp/rpm" --define "_dbpath $tmp/rpm/db" \
    --define "app_version ${VERSION/-/~}" --define "staged_root $root" \
    --buildroot "$tmp/rpm/buildroot" packaging/linux/g3code.spec
mv "$tmp/rpm/RPMS/x86_64/"*.rpm "$rpm"
scripts/write-update-manifest.sh "$rpm" "$DIST_DIR/g3code-update-rpm.json"
