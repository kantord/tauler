#!/usr/bin/env bash
# Starts Sway inside a machine that is reachable over SSH, and brings its two sockets to
# where the `switch` example looks for them. Start that first.
#
#   taulerbox/examples/switch/machine.sh DIR [SSH OPTIONS] USER@HOST
#
# The machine needs `sway` and `waypipe`, and an sshd that allows socket forwarding.
# MACHINE_SWAY replaces the `sway` command, for example to pass a config file.
set -euo pipefail

if [ $# -lt 2 ]; then
    sed -n '2,8s/^# \{0,1\}//p' "$0" >&2
    exit 2
fi
mkdir -p "$1"
dir=$(realpath "$1")
shift

# Resolved in the machine, because its user may not be root.
remote=$(ssh "$@" 'd=$(mktemp -d) && echo "$d"')
rm -f "$dir/sway.sock" "$dir/waypipe.sock"

# Waypipe stays a program of its own (it is GPL). Nothing is compressed: between a machine
# and its own host that only costs time.
WAYLAND_DISPLAY="$dir/wayland.sock" waypipe --no-gpu --compress none \
    --socket "$dir/waypipe.sock" client &
waypipe=$!
trap 'kill "$waypipe" 2>/dev/null; rm -f "$dir/sway.sock" "$dir/waypipe.sock"' EXIT
until [ -S "$dir/waypipe.sock" ]; do
    kill -0 "$waypipe"
    sleep 0.05
done

# SWAYSOCK decides where Sway puts its IPC socket. Pixman, because there is no graphics
# card in the machine yet.
ssh -o ExitOnForwardFailure=yes \
    -R "$remote/waypipe.sock:$dir/waypipe.sock" \
    -L "$dir/sway.sock:$remote/sway.sock" \
    "$@" "XDG_RUNTIME_DIR=\${XDG_RUNTIME_DIR:-$remote} SWAYSOCK=$remote/sway.sock \
        WLR_BACKENDS=wayland WLR_RENDERER=pixman \
        waypipe --no-gpu --compress none --socket $remote/waypipe.sock \
        server -- ${MACHINE_SWAY:-sway}"
