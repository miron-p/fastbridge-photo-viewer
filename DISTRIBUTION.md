# FastBridge Photo Viewer · proposed 1.2 distribution plan

Start from v1.1.0. Keep Windows x64 supported throughout. Prioritize a native Windows 11 ARM64 preview and Ubuntu 24.04 x64 package in parallel, then qualify Linux ARM64. Each target can ship independently after its own checks. No change to the editor, catalog format or default file associations is required.

| Target | Rust target | First test artifact | Release package |
| --- | --- | --- | --- |
| Windows 11 ARM64 | aarch64-pc-windows-msvc | ZIP with app-local DLL and isolated portable profile | ARM64 MSI |
| Windows x64 | x86_64-pc-windows-msvc | Existing MSI as regression control | x64 MSI |
| Ubuntu 24.04 x64 | x86_64-unknown-linux-gnu | Native binary and test .deb | amd64 .deb |
| Ubuntu 24.04 ARM64 | aarch64-unknown-linux-gnu | Native binary and test .deb | arm64 .deb |

## FastBridge 2.0 package verification

The [native workflow](.github/workflows/native.yml) checks the current packages on disposable GitHub runners. Inspect the installation steps for the exact commit before counting a target as tested.

| Target | Direct upgrade sources | Installed build checks |
| --- | --- | --- |
| Windows x64 | 1.1.0 and 1.9.0 independently | Clean install, each upgrade, removal, portable ZIP |
| Windows ARM64 | 1.2.0 preview | Clean install, upgrade, removal, portable ZIP |
| Ubuntu 24.04 amd64 and arm64 | Matching 1.2.0 preview | Clean install, upgrade, X11 exercises, removal |

The [package checks](.github/package_checks.py) pin the public installer hashes and run the installed application from a temporary working directory on copies of the five CC0 samples. Each must produce an embedded preview and a RAW render without changing the original bytes. Windows also compares installed files with the ZIP and runs the extracted portable copy after uninstalling. Ubuntu verifies the upgraded executable against the release build and checks that a generated local proof and its profile remain after package removal.

These checks cover package transitions. They do not prove migration of every historical setting or replace physical GPU, display and camera testing. The original 1.2 planning checklist follows.

## 1. Reproducible builds

- [ ] Create a read-only pull-request build matrix using windows-2022, windows-11-arm, ubuntu-24.04 and ubuntu-24.04-arm. Verify installed toolchain architecture. Pin action revisions and Rust, use Cargo.lock, verify external downloads and key caches by OS, architecture, toolchain and dependency versions.
- [ ] Run regular tests plus sample-backed tests with the five checksum-verified CC0 photos. Generate the printer reference fixtures separately. Report skips explicitly. Keep personal archives, paths, catalogs and device identifiers out of CI and release artifacts.
- [ ] Inspect each executable and its native libraries for matching architecture and missing dependencies. Generate target-specific notices and hashes. Exercise software graphics in CI where available and record hardware tests separately.

## 2. Windows ARM64 preview

- [ ] Split setup.ps1 by target. Keep the existing x64 LibRaw download for x64. Build pinned LibRaw 0.22.3 from verified source with the ARM64 MSVC toolchain and matching headers, import library and DLL. Point LIBRAW_DIR to that build. Verify the C metadata bridge against those headers. Avoid x86 NASM setup on ARM64.
- [ ] Test bundled SQLite, JPEG, HEIC, AVIF, GPU shaders, Windows Imaging Component and portable device support. Confirm a native ARM64 process and hardware DX12 adapter on the laptop. Record software fallback separately.
- [ ] Ship a preview ZIP containing fastbridge.exe, native libraw.dll, portable.flag, lenses and notices. Extract into a fresh writable folder. Keep the trial catalog separate. Test a read-only sample folder first.
- [ ] Parameterize installer.py, including WiX target, package platform, artifact name and component identities. Verify tool support for ARM64 and the native runtime requirement. Test x64 emulation to native upgrade, repair, downgrade prevention, shortcuts and uninstall. Avoid competing installers owning the same paths. Preserve the existing profile and provide a backup/rollback procedure.

## 3. Linux distribution

- [ ] Replace the old local WSL staging assumptions with native Ubuntu builds. Use package-provided LibRaw and libjpeg-turbo development files where compatible. Check supported cameras against Windows and pin a newer decoder if needed. Derive shared-library dependencies with Debian packaging tools. Avoid hard-coded x86 paths and bundled graphics drivers.
- [ ] Install the executable, icon, desktop entry, notices and optional Lensfun data discovery. Test launching with an empty selection and a folder. Add photo MIME associations only after opening an individual image selects that image. Preserve user defaults.
- [ ] Check installation, upgrades and removal on clean Ubuntu systems. Test Wayland and X11, GPU acceleration, scaling, monitor colour profiles, file dialogs, removable drives, XMP sidecars, USB camera import and optional gphoto2. Keep erase disabled by default.
- [ ] After .deb validation, evaluate Flatpak for broader distribution. Test directory access, sibling sidecars, reopened folders, external editors, removable media and camera permissions before submitting to Flathub. Consider AppImage if portable use is a priority. Test other distributions separately before claiming support.

## 4. Laptop performance and release decisions

- [ ] Record model, CPU, RAM, OS version, GPU driver, power mode and storage type locally. On each Windows 11 ARM laptop compare the current x64 build under emulation if it runs, a same-revision x64 build and native ARM64. Use separate fresh profiles with the same local photos. Avoid running two builds against one catalog.
- [ ] Run three paired trials per build, alternating order. Time cold launch to usable grid, first RAW preview, 1,024 sequential visits fresh and reopened, random jumps, zoom, editor return and full-size JPEG export. Log median and p95 visit times, failed renders, peak working set on Windows or RSS on Linux, GPU backend and battery versus plugged-in mode. Note OS cache state. Compare results within each machine and OS.
- [ ] Keep browsing speed first and 400 MB as a soft browsing target. Investigate sustained excess memory, regressions above 10% in median or p95, and growth through repeated folder changes. Document any speed/memory tradeoff. Profile src/packed.rs before adding NEON. Require pixel-exact parity with the portable decoder for cache changes.
- [ ] Verify Sony ARW, Nikon NEF, Olympus ORF, Canon CR2 and DNG plus JPEG, TIFF, HEIC and AVIF. Test corrupt files, edited previews, metadata round trips, export colour, catalog backup/restore and a disconnected card. Any original-file damage, unexplained catalog change or reproducible crash blocks release.
- [ ] Publish prereleases with explicit OS and architecture labels. Promote each package after clean-machine install/update/removal, physical GPU and sample tests. Attach SHA-256 checksums, disclose signing status and record known limitations. Keep 1.1.0 available for rollback.

## Evidence and references

The previous Grainstride WSL2 run used software Vulkan. It does not qualify a native Linux GPU or camera. Windows setup.ps1 and installer.py currently assume x64. src/packed.rs already guards BMI2/SSE2 and falls back to scalar decoding. The public FastBridge release has yet to be verified on ARM.

[Rust targets](https://doc.rust-lang.org/rustc/platform-support.html) · [GitHub runner labels](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) · [Windows emulation](https://learn.microsoft.com/en-us/windows/arm/apps-on-arm-x86-emulation) · [Flatpak permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html)
