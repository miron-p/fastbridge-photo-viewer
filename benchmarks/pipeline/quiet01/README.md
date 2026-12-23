# FastBridge quiet measurements on Windows x64

Bridge comparisons are deferred until local desktop access. These standalone measurements cannot establish a relative speed advantage. No stress runs are included.

## Five independent batches

The optimized Rust harness ran production import, preview and export code on a Ryzen 5 PRO 5650GE with 32 GB RAM. Each batch used eight local RAW copies totalling 121.7 MB, a new destination and disabled FastBridge disk caching. Windows file caching remained enabled. Each run passed the preceding 15-second CPU and disk checks in [idle.csv](idle.csv). Lightroom and the other FastBridge windows were closed. Bridge was idle. System activity was sampled at one-second intervals. GPU load was not recorded.

| Stage | Median | Range |
|---|---:|---:|
| Scan, select new files, copy and verify | 0.569 s | 0.540 to 0.630 s |
| Read eight browser previews | 236 ms | 232 to 314 ms |
| Read those previews again from memory | 0.8 ms | 0.8 to 1.1 ms |
| Full-size edited JPEG export | 9.332 s | 9.039 to 9.770 s |

[Batch data](fastbridge.csv) includes sampled export working sets. The edit uses +0.50 EV, per-photo auto WB, an S curve and blue shadow grading. Quality was 90. All 40 imported files matched their sources and all 40 JPEGs decoded. Repeated outputs matched after excluding only ICC creation time. These times exclude human operation and desktop display. USB transfer remains unmeasured.

## Preview and Develop priorities

[Format observations](formats.csv) cover one pass over 34 files. The first NEF is the Z f. All returned a tile, preview and editable source. The tile path also creates a reusable browser preview. Reuse measures an immediate cache lookup. Source measures full editable data loading. Render measures the default CPU rendering path at a 1920-pixel long edge. These are diagnostic samples, not representative format averages or time to visible UI. No claim is made for missing formats or camera variants.

- Prioritize a correct first Develop view while the full source loads, then reuse the source on return within a bounded memory budget. The Z f took 2.67 s for source loading. FFF and 3FR exceeded four seconds.
- Investigate DNG, WebP, MDC, HEIC and AVIF preview decoding. Ensure embedded previews respect orientation and existing edits.
- One fresh native pass scanned 34 entries in 24 ms. Preview-ready median was 2.7 ms and p95 was 274 ms with prefetch. The process peak reached 439.5 MB by visit five. Visit-end samples stayed below 314 MB and ended at 290 MB. Profile overlapping allocations before attributing the peak to a codec. A clean reopened desktop pass is pending.

Repeat the desktop work locally with matched Bridge and Camera Raw observations. Separate first visible image from fully editable state and keep OS cache state consistent.
