#!/bin/bash
set -euo pipefail
asset="${1:?expected asset path}"
out="${2:?expected manifest path}"
tag="${TAG:-v${VERSION:?expected VERSION}}"
if command -v sha256sum >/dev/null; then
    hash="$(sha256sum "$asset")"
else
    hash="$(shasum -a 256 "$asset")"
fi
printf '{"version":"%s","url":"https://github.com/gregor-tokarev/g3code/releases/download/%s/%s","sha256":"%s"}\n' \
    "$VERSION" "$tag" "$(basename "$asset")" "${hash%% *}" > "$out"
