#!/bin/sh
# Wait for the old server's lock to be released. All three paths are on
# the installation volume, so both renames are atomic.
pid=$1 current=$2 new=$3 work=$4 base=$5 os=$6
backup="$current.previous"
while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done
trap 'rm -rf "$work"' EXIT

launch() {
    if [ "$os" = macos ]; then
        /usr/bin/open -n --env "G3CODE_UPDATE_PENDING=$work" "$current" --args --base-dir "$base"
    else
        G3CODE_UPDATE_PENDING="$work" "$current" --base-dir "$base" &
        child=$!
    fi
}

if [ -e "$backup" ] || [ -L "$backup" ] || ! mv "$current" "$backup"; then
    launch
    exit 1
fi
if ! mv "$new" "$current"; then
    mv "$backup" "$current" && launch
    exit 1
fi
if touch "$work/pending" && launch; then
    waited=0
    while [ -e "$work/pending" ] && [ "$waited" -lt 120 ]; do
        sleep 1
        waited=$((waited + 1))
    done
    if [ ! -e "$work/pending" ]; then
        rm -rf "$backup"
        exit 0
    fi
    if [ "$os" = macos ]; then
        executable=$(printf '%s' "$current/Contents/MacOS/g3code" | sed 's/[][\.*^$()+?{}|]/\\&/g')
        pkill -KILL -f "^$executable --base-dir " || true
    else
        kill -KILL "$child" 2>/dev/null || true
    fi
fi
mv "$current" "$work/failed" && mv "$backup" "$current" && launch
