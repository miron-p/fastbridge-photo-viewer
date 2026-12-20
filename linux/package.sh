#!/bin/bash
# Native-only package for the current host. Build the locked release first.
set -euo pipefail
export LC_ALL=C
arch=$(dpkg --print-architecture)
case "$arch" in
    amd64) machine='Advanced Micro Devices X86-64' ;;
    arm64) machine='AArch64' ;;
    *) echo "Unsupported CPU: $arch" >&2; exit 1 ;;
esac
exe="${CARGO_TARGET_DIR:-target}/release/fastbridge"
test -x "$exe"
if ! readelf -h "$exe" | grep -E "Machine: +$machine$"; then
    echo "Expected a native $arch build" >&2
    exit 1
fi
version=$(python3 -c 'import tomllib; print(tomllib.load(open("Cargo.toml","rb"))["package"]["version"].replace("-", "~"))')
dpkg --validate-version "$version"
mkdir -p target/deb
out=$(realpath target/deb)
package="fastbridge_${version}_${arch}.deb"
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
root="$work/pkg"
usr="$root/usr"
doc="$usr/share/doc/fastbridge"
binary="$usr/lib/fastbridge/fastbridge"
install -Dm755 "$exe" "$binary"
install -Dm755 linux/fastbridge "$usr/bin/fastbridge"
install -Dm644 linux/fastbridge.desktop "$usr/share/applications/fastbridge.desktop"
install -Dm644 assets/fastbridge.png "$usr/share/icons/hicolor/256x256/apps/fastbridge.png"
install -Dm644 assets/fastbridge.svg "$usr/share/icons/hicolor/scalable/apps/fastbridge.svg"
if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate "$usr/share/applications/fastbridge.desktop"
fi
install -Dm644 LICENSE "$doc/copyright"
install -m644 NOTICES.md THIRD-PARTY.csv RECOVERY.md WORKFLOW-1.9.md GALLERIES-1.9.md DETAIL-1.9.md VERSIONS-1.9.md EDITING.md MASKS-1.3.md PERF-1.3.md ROADMAP-2.0.md linux/README.md "$doc"
install -d "$doc/tools"
install -m644 tools/perf13_windows_x64*.csv tools/perf18_windows_x64.csv tools/perf181_windows_x64.csv tools/perf19_windows_x64.csv "$doc/tools"
python3 -c 'from notices import notices, source; import sys; sys.stdout.buffer.write(notices(source("THIRD-PARTY.csv"),"linux"))' >"$doc/Cargo.txt"
gzip -n -9 "$doc/Cargo.txt"
mkdir "$work/debian" "$root/DEBIAN"
printf 'Source: fastbridge\n\nPackage: fastbridge\nArchitecture: any\n' >"$work/debian/control"
# Allow an isolated build sysroot to provide Debian shlibs metadata.
if [[ -n "${FASTBRIDGE_SHLIBS:-}" ]]; then
    install -m644 "$FASTBRIDGE_SHLIBS" "$work/debian/shlibs.local"
fi
deps=$(cd "$work" && dpkg-shlibdeps -O "$binary")
[[ "$deps" == shlibs:Depends=*libraw* && "$deps" == *libjpeg* ]]
cat >"$root/DEBIAN/control" <<EOF
Package: fastbridge
Version: $version
Section: graphics
Priority: optional
Architecture: $arch
Maintainer: miron-p <121255799+miron-p@users.noreply.github.com>
Homepage: https://github.com/miron-p/fastbridge-photo-viewer
Depends: ${deps#shlibs:Depends=}, libvulkan1, libxkbcommon0, libwayland-client0, libx11-6, libxcursor1, libxi6, libxrandr2, libxkbcommon-x11-0
Recommends: liblensfun-data-v1, xdg-desktop-portal, vulkan-icd
Suggests: gphoto2
Installed-Size: $(du -sk "$usr" | cut -f1)
Description: A fast desktop photo viewer, built with Rust.
 Browse, organize and develop RAW files and other photographs offline.
EOF
chmod 755 "$root" "$root/DEBIAN"
dpkg-deb --root-owner-group --build "$root" "$work/$package"
dpkg-deb --info "$work/$package"
dpkg-deb --extract "$work/$package" "$work/unpacked"
cmp "$exe" "$work/unpacked/usr/lib/fastbridge/fastbridge"
test -x "$work/unpacked/usr/bin/fastbridge"
install -m644 "$work/$package" "$out/$package"
(cd "$out" && sha256sum "$package" >"$package.sha256")
