#!/bin/bash
# Requires the public five-file sample set, an X11 or Wayland display and Vulkan.
set -euo pipefail
app=${1:-/usr/bin/fastbridge}
test -x "$app"
test -f "samples/Nikon D40X.NEF"
temp=$(mktemp -d)
trap 'rm -rf -- "$temp"' EXIT
export GRAINSTRIDE_DATA_HOME="$temp/data" GRAINSTRIDE_CACHE_HOME="$temp/cache"
export WGPU_BACKEND=${WGPU_BACKEND:-vulkan}
timeout 180 "$app" --probe ./samples
GRAINSTRIDE_RAW_TEST=save timeout 180 "$app" --smoke ./samples | tee "$temp/smoke.log"
grep -q 'Saved edit visible in browser:' "$temp/smoke.log"
