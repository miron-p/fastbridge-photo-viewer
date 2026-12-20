# FastBridge RAW compatibility · 1.2.2

[Interactive catalog](RAW-cameras.html) · [CSV inventory](RAW-cameras.csv) · [57 public samples and hashes](raw-1.2.2.csv) · [Priorities](RAW-PLAN.md)

The Windows x64 build recognizes **35 RAW extensions**. At least one example of 28 extensions has opened in the 16-bit editor. BAY, CAP, DCS, K25, MEF, PTX and QTK still need samples. The 1,258 entries from LibRaw 0.22.3 include aliases and compression restrictions. They are not a count of verified cameras.

## Evidence

Across the 1.2.1 baseline and 1.2.2 tests, **102 of 104 files** returned non-uniform, full-resolution 16-bit linear RGB without an integrity warning. One Nikon Z5 II HE sample returned pixels with a data warning. The ARRI Alexa Mini ARI sample failed and remains excluded. Four additional downloads (two GoPro GPR, two Casio CAM) remain outside the file filter and the 104 count. No AI or external conversion service is involved.

- The baseline consists of [40 public samples](raw-compatibility.csv), [five original fixtures](samples.csv), [Austin Mann's 48 MP ProRAW](https://www.austinmann.com/trek/iphone-14-pro-camera-review-scotland) and five private Z f HE★ files. The baseline CSV retains historical results. The Sigma DP1 and Raspberry Pi OV5647 failures now pass. All five private NEFs passed again.
- [The 1.2.2 manifest](raw-1.2.2.csv) adds 53 editor samples and four exclusions. The catalog also records which files require full decoding for previews. No private images, names or paths are in the manifests.
- Seven files were developed with +0.5 EV and exported to JPEG and TIFF. The automated test reopened each output and checked for non-uniform pixels. These were Sigma DP1 and dp2 Quattro, Sinarback eVolution 75, Pi OV5647 and IMX477, Leica M Monochrom and Samsung SM-S901E. The low-level tests cover decoding and export. They do not measure colour fidelity or replace hardware testing on ARM64 and Linux.

## Changes and boundaries

| Format | Tested scope |
|---|---|
| Sigma X3F | DP1, SD14, SD15, DP2 Merrill and dp2 Quattro. Bounded directory reads for embedded JPEG previews. Sensor processing uses [x3f-core](https://github.com/sagwaco/x3fuse-core). The existing editor clamps extended linear values to 16-bit RGB. No X3I merging or Sigma-specific colour modes. |
| Sinar STI | eVolution 75 through LibRaw. |
| Raspberry Pi RAW | JPEG plus Broadcom trailer. OV5647 model spelling is normalized in memory. IMX219 passed via LibRaw. New IMX477 support covers the 4056 × 3040 RAW12 layout with BGGR, using the PyDNG calibration from LibRaw 0.22.3. |
| DNG | Single-channel Leica M Monochrom. Samsung SM-S901E with [JPEG XL](https://github.com/tirr-c/jxl-oxide) compression 52546 in one little-endian 16-bit RGB LinearRaw strip, up to 52 MP. Other layouts, tiled JPEG XL and newer iPhone JPEG XL variants remain unverified. Standard DNG and Apple ProRAW results include seven iPhones through 14 Pro at 48 MP. |
| Canon CR3 | HEVC HDR PQ previews on EOS R8 and R5 Mark II. The embedded image is converted to SDR for browsing. Full editing continues to use the sensor data. Single-run preview observations were 168 and 116 ms respectively versus 2691 and 5384 ms using full decoding on the development PC. This is not a controlled benchmark. |
| Nikon NEF | HE and HE★ via [ticoraw](https://github.com/lukaj99/ticoraw) after LibRaw reports unsupported compression. Z f HE★, Z f / Z8 / Z9 / Z6 III HE, and additional classic compression samples. Active-area dimensions can exceed the camera JPEG crop. |
| Other coverage | New public tests include recent Sony, Fujifilm, Olympus / OM System, Canon, Nikon, Leica, Ricoh, Google, Panasonic, DJI and Huawei cameras. Large Fujifilm X-Trans full decodes can take tens of seconds. |

The default sensor ceiling is 100 MP and source files are limited to 256 MiB. Full development may use substantially more memory than browsing. The 400 MB browsing target has not been remeasured for this build.

## Reproduce

Use the URLs and SHA-256 columns in the linked manifests. Put accepted fixtures in a clean, writable test folder. Set FASTBRIDGE_RAW_SAMPLES to that path and run `cargo test --release --locked local_raw_editor_samples -- --nocapture`. Missing environment variables skip the optional tests. For JPEG and TIFF tests, set FASTBRIDGE_EXPORT_SAMPLES and run `cargo test --release --locked raw_compatibility_exports -- --nocapture`. Results are written to a new directory under target.

Use `fastbridge --probe <folder>` separately. The command also counts a missing embedded preview as a failure even when sensor development succeeds. Selecting known failures or unsupported extensions in a folder is not a substitute for checking each result. A displayed JPEG alone never qualifies as a successful RAW edit.