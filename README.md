<p align="center"><img src="assets/fastbridge.png" width="104" alt="FastBridge icon"></p>
<h1 align="center">FastBridge Photo Viewer</h1>
<p align="center">A fast desktop photo viewer, built with Rust.</p>
<p align="center"><a href="https://github.com/miron-p/fastbridge-photo-viewer/releases/latest"><strong>Download for Windows x64</strong></a> · <a href="HISTORY.md">Development history</a> · <a href="LICENSE">MIT licence</a></p>

Open a folder and start reviewing photos. FastBridge uses embedded previews, a local disk cache and GPU rendering to keep browsing responsive. It works offline without an account, AI models or an Adobe subscription.

## FastBridge 1.8.1

This is the development version on main. The latest published installer may be older. For a specific commit, check its [native package build](https://github.com/miron-p/fastbridge-photo-viewer/actions/workflows/native.yml) for available artifacts.

Find tools by name or effect with **Ctrl+F**, show only **Changed** panels, inspect sharp edges with **Shift+F** and switch between RGB channels. For faster culling, enable **Label → Advance after keyboard rating or reject**. [Workflow guide](EDITING.md#v181)

Compare detail at 100%, protect highlight colour and refine repairs. [Editing guide and limitations](EDITING.md#v18)

Refine eyes and portrait masks from hand-placed anchors. [Editing guide and limitations](EDITING.md#v17)

Guide a foreground, sky or magnetic lasso selection. [Editing guide and limitations](EDITING.md#v16)

Shape tone, colour and detail inside a mask. [Editing guide and limitations](EDITING.md#v15)

Select connected colours with the wand or brush and refine the edges. [Editing guide and limitations](EDITING.md#v14)

Build [editable mask groups](MASKS-1.3.md) with brushes, gradients and colour or luminance ranges. Rename, hide and duplicate whole adjustments. Existing six-slot recipes still open. Keep a catalog backup before upgrading because earlier versions cannot read grouped edits. See the [browsing measurements](PERF-1.3.md) and [roadmap to 2.0](ROADMAP-2.0.md).

Version 1.2.2 adds Sigma X3F, Sinar STI, Raspberry Pi RAW, monochrome and selected JPEG XL DNGs, and faster Canon HDR previews. It includes the Nikon High Efficiency support introduced in 1.2.1. See the [camera compatibility report](RAW.md) and [third-party notices](NOTICES.md).

The [native build workflow](https://github.com/miron-p/fastbridge-photo-viewer/actions/workflows/native.yml) builds Windows and Ubuntu 24.04 on x64 and ARM64. For the [available packages](https://github.com/miron-p/fastbridge-photo-viewer/releases), select **arm64** on Windows on Arm and **x64** on Intel or AMD. Extract the portable ZIP to a writable folder for an isolated test. Keep portable.flag next to the executable. For Ubuntu use the [DEB guide](linux/README.md).

On touchscreens, pinch the thumbnail grid to resize images. Swipe left or right at Fit in Review, pinch to zoom, drag while enlarged and double-tap to switch between Fit and 100%. The editor and comparison views accept two-finger gestures. Enable **Preferences → Appearance → Larger controls for touchscreens** for bigger controls. Physical pen, touch and GPU behavior still needs checking on individual laptops.

## Browsing measurements for 1.8

Five paired Windows x64 rounds used the [1.3 protocol](PERF-1.3.md#protocol) with 2,048 paths built from five repeated public RAW captures, 256 visits per pass and separate profiles. Each build completed 2,560 visits. Values are medians of pass percentiles and maximum sampled working set. Times include presentation. The OS file cache was left intact.

| Build | App cache | Median visit | p95 visit | Peak MB |
|---|---|---:|---:|---:|
| 1.3 | Fresh | 17.21 ms | 38.20 ms | 275.36 |
| 1.8 | Fresh | 17.03 ms | 38.28 ms | 275.79 |
| 1.3 | Reopened | 6.59 ms | 10.98 ms | 261.55 |
| 1.8 | Reopened | 6.59 ms | 10.99 ms | 263.29 |

Browsing performance was similar within this run. [Raw measurements](tools/perf18_windows_x64.csv) cover browsing without edits on one PC. Unique captures, external drives, editing and export can use more time or memory.

A separate [1.8.1 verification run](tools/perf181_windows_x64.csv) completed three rounds using the same workload. Median visits were 17.51 ms fresh and 6.52 ms reopened. Maximum sampled working set was 274.48 MB while browsing. The separate Nikon editor smoke test reached 559.82 MB. The 400 MB target applies to browsing.

## Get started on Windows

Download the MSI and run it on Windows x64. The installer is unsigned, so Windows may show an unknown publisher warning. Use `Get-FileHash` on your downloaded MSI and compare it with the checksum for that version. The app needs the Microsoft Visual C++ x64 runtime and a compatible graphics driver.

Open **FastBridge Photo Viewer** from Start or the desktop. Choose **File → Open Folder**. Press **F1** to explore the shortcuts. You can also launch `fastbridge.exe "D:\Photos"`.

## What you can do

- [Browse and compare](BROWSER-1.0.md) in tabs, a filmstrip or full screen. Rate, label, filter and stack images.
- [Import from a card or camera](IMPORT-1.0.md) with verified copies. Source deletion is off by default.
- [Work with metadata](METADATA-1.0.md), XMP, keywords and [GPS locations](PLACES-1.0.md).
- Develop RAW files and JPEGs with curves, masks, [colour adjustments and lens corrections](COLOUR-1.0.md). The [RAW compatibility report](RAW.md) covers 28 tested extensions, including Nikon High Efficiency NEFs. Camera and codec support varies.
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
