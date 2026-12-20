<p align="center"><img src="assets/fastbridge.png" width="104" alt="FastBridge icon"></p>
<h1 align="center">FastBridge Photo Viewer</h1>
<p align="center">A fast desktop photo viewer, built with Rust.</p>
<p align="center"><a href="https://github.com/miron-p/fastbridge-photo-viewer/releases/latest"><strong>Download for Windows x64</strong></a> · <a href="HISTORY.md">Development history</a> · <a href="LICENSE">MIT licence</a></p>

Open a folder and start reviewing photos. FastBridge uses embedded previews, a local disk cache and GPU rendering to keep browsing responsive. It works offline without an account, AI models or an Adobe subscription.

## 1.2 preview

The [native build workflow](https://github.com/miron-p/fastbridge-photo-viewer/actions/workflows/native.yml) builds Windows and Ubuntu 24.04 on x64 and ARM64. For the [preview releases](https://github.com/miron-p/fastbridge-photo-viewer/releases), select **arm64** on Windows on Arm and **x64** on Intel or AMD. Extract the portable ZIP to a writable folder for an isolated test. Keep portable.flag next to the executable. For Ubuntu use the [DEB guide](linux/README.md).

On touchscreens, pinch the thumbnail grid to resize images. Swipe left or right at Fit in Review, pinch to zoom, drag while enlarged and double-tap to switch between Fit and 100%. The editor and comparison views accept two-finger gestures. Enable **Preferences → Appearance → Larger controls for touchscreens** for bigger controls. Physical pen, touch and GPU behavior still needs checking on individual laptops.

## Get started with 1.1

Download the MSI and run it on Windows x64. The installer is unsigned, so Windows may show an unknown publisher warning. Compare the output of `Get-FileHash .\FastBridge-Photo-Viewer-1.1.0-x64.msi` with the release checksum. The app needs the Microsoft Visual C++ x64 runtime and a compatible graphics driver.

Open **FastBridge Photo Viewer** from Start or the desktop. Choose **File → Open Folder**. Press **F1** to explore the shortcuts. You can also launch `fastbridge.exe "D:\Photos"`.

## What you can do

- [Browse and compare](BROWSER-1.0.md) in tabs, a filmstrip or full screen. Rate, label, filter and stack images.
- [Import from a card or camera](IMPORT-1.0.md) with verified copies. Source deletion is off by default.
- [Work with metadata](METADATA-1.0.md), XMP, keywords and [GPS locations](PLACES-1.0.md).
- Develop RAW files and JPEGs with curves, masks, [colour adjustments and lens corrections](COLOUR-1.0.md). The sample set covers Sony ARW, Nikon NEF, Olympus ORF, Canon CR2 and DNG. Camera and codec support varies.
- [Merge photographs](MERGE-1.0.md) and [export batches](EXPORT-1.0.md). [Import supported Camera Raw settings](MIGRATION-1.0.md) as approximations. Compare critical edits before migrating.
- [Back up or restore the catalog](RECOVERY.md). Keep a separate backup of your originals.

## Upgrading from Grainstride

Close Grainstride before opening FastBridge. The existing Grainstride profile and cache paths and GRAINSTRIDE_* environment variables are retained for continuity. Portable profiles stay with their portable copy. Uninstalling via Windows Settings leaves the catalog and photo folders alone.

## Build from source

On Windows x64 install current stable Rust (MSVC), Visual Studio C++ Build Tools and a Windows SDK. Run in PowerShell from the project root.

```powershell
.\setup.ps1 -Samples
cargo test --locked --release
cargo run --locked --release -- "D:\Photos"
```

Omit `-Samples` to skip the five optional CC0 test photos from raw.pixls.us. The setup script verifies LibRaw and NASM downloads. See [Windows packaging](BUILD.md) for MSI instructions. See the [distribution and test plan](DISTRIBUTION.md) for other targets.

## Licence

Original code and icon under [MIT](LICENSE). See [third-party notices](NOTICES.md) for dependencies and data. FastBridge is an independent project with no affiliation with Adobe.
