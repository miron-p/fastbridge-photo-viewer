# FastBridge Photo Viewer for Ubuntu

The initial Linux targets are Ubuntu 24.04 on Intel/AMD 64-bit (amd64) and ARM64 (arm64). Use a desktop with a Vulkan-capable driver and a working file chooser portal. Native Wayland, X11, individual GPUs and camera devices need separate hardware validation.

## Try a package

1. Check your architecture with `dpkg --print-architecture`. Download the matching .deb and SHA256SUMS.txt into a new directory.
2. Run `sha256sum -c SHA256SUMS.txt`, then `sudo apt install ./fastbridge_*.deb` from that directory.
3. Launch **FastBridge Photo Viewer** from the desktop applications menu, or run `fastbridge "/path/to/photos"`. Choose **File → Open Folder**. The package leaves existing file associations alone.
4. To remove the application, run `sudo apt remove fastbridge`. User catalogs and caches are stored separately. Back up your catalog and originals before trying a new version.

For lens corrections install `liblensfun-data-v1`. The app looks under `/usr/share/lensfun/version_1`. For USB camera support install `gphoto2` and use the application's import dialog. Keep source deletion off when testing.

## Native build

Run from the repository root on each architecture. Install current stable Rust with Cargo and a C/C++ toolchain. Build dependencies include these Ubuntu packages.

```sh
sudo apt install build-essential pkg-config libraw-dev libjpeg-dev nasm dpkg-dev python3 desktop-file-utils
cargo build --release --locked
cargo test --release --locked
bash linux/package.sh
```

The package script checks ELF architecture and derives native dependencies from the build host. Build on the oldest supported Ubuntu release for that series. Files appear in `target/deb` with a local .deb.sha256 file. CI includes SHA256SUMS.txt in the artifact. The launcher keeps the previous glibc arena and trim defaults to limit retained memory while browsing. User overrides take precedence.

## Installed checks

Supply the five checksum-verified public images named in samples.csv under samples/ and run `bash linux/smoke.sh`. This checks RAW decode and the edited preview handoff using a temporary profile. For automation, install xvfb, xauth and mesa-vulkan-drivers and use `xvfb-run -a bash linux/smoke.sh`. Software rendering validates functionality only. Compare cold and reopened browsing times, peak RSS and GPU use on physical hardware.
