#!/bin/sh
# The backup and unpacked update live on the installation volume. Each
# attempt owns one private staging folder. Never touch a legacy .previous.
pid=$1 current=$2 new=$3 work=$4 base=$5 os=$6
backup="$work/previous"
phase=waiting
child=

launch() {
    if [ "$os" = macos ]; then
        /usr/bin/open -n --env "G3CODE_UPDATE_PENDING=$work" "$current" --args --base-dir "$base" </dev/null
    else
        G3CODE_UPDATE_PENDING="$work" "$current" --base-dir "$base" </dev/null &
        child=$!
    fi
}

stop_candidate() {
    if [ "$os" = macos ]; then
        # LaunchServices does not return the application PID. Only stop the
        # instance that registered in this attempt's private directory.
        [ -f "$work/pid" ] && read -r child <"$work/pid" || return
        case "$child" in ''|*[!0-9]*) return ;; esac
        [ "$child" -gt 1 ] || return
        actual=$(/bin/ps -ww -p "$child" -o command= 2>/dev/null) || return
        [ "$actual" = "$current/Contents/MacOS/g3code --base-dir $base" ] || return
    fi
    if [ -n "$child" ]; then
        kill -KILL "$child" 2>/dev/null || true
    fi
}

cleanup() {
    trap '' HUP INT TERM
    if [ -e "$backup" ] || [ -L "$backup" ]; then
        [ "$phase" != waiting ] || return
        if [ "$phase" = checking ] && [ ! -e "$work/pending" ]; then
            # The new desktop opened its window. The backup is expendable.
            rm -rf "$backup" || return
        else
            if [ -e "$current" ] || [ -L "$current" ]; then
                # Only move the candidate after its rename succeeded.
                [ ! -e "$new" ] && [ ! -L "$new" ] || return
                stop_candidate
                mv "$current" "$work/failed" || return
            fi
            mv "$backup" "$current" || return
            if [ "$os" = linux ]; then
                # There is nothing left to monitor. Replace the installer
                # so the restored app inherits neither the lock on stdin
                # nor ignored signals from cleanup or an async shell job.
                rm -rf "$work"
                trap - EXIT HUP INT TERM
                exec "$current" --base-dir "$base" </dev/null
            fi
            launch
        fi
    fi
    rm -rf "$work"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done

if [ -e "$backup" ] || [ -L "$backup" ] || ! touch "$work/pending"; then
    launch
    exit 1
fi
phase=swapping
if ! mv "$current" "$backup"; then
    launch
    exit 1
fi
mv "$new" "$current" || exit 1
phase=checking
launch || exit 1
waited=0
while [ -e "$work/pending" ] && [ "$waited" -lt 120 ]; do
    if [ -n "$child" ] && ! kill -0 "$child" 2>/dev/null; then
        child=
        break
    fi
    sleep 1
    waited=$((waited + 1))
done
[ ! -e "$work/pending" ]
