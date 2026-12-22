#!/bin/bash
# Keep the window manager and both Develop windows on a private X server.
set -euo pipefail
app=${1:-/usr/bin/fastbridge}
test -x "$app"
export WGPU_BACKEND=vulkan
unset WAYLAND_DISPLAY WAYLAND_SOCKET
xvfb-run -a -s "-screen 0 1366x768x24" bash -eu -o pipefail -s -- "$app" <<'SESSION'
openbox --sm-disable &
wm=$!
trap 'kill "$wm" 2>/dev/null || true; wait "$wm" || true' EXIT
for attempt in {1..100}; do
    kill -0 "$wm"
    if xprop -root _NET_SUPPORTING_WM_CHECK | grep -q 'window id # 0x'; then
        python3 tools/linked_detail.py "$1" --recover
        kill -0 "$wm"
        exit 0
    fi
    sleep 0.1
done
echo "Openbox did not claim the test display" >&2
exit 1
SESSION
