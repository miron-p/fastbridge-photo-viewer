# Session browsing and Develop measurements

Windows x64, Ryzen 5 PRO 5650GE, 32 GB RAM, DX12. FastBridge 1.9.2 local builds. [Remote Bridge comparison](remote.md) and [remote FastBridge measurements](remote/native.csv) are separate. No Adobe speed or memory ratios can be inferred.

## What changed

1. Visible grid work now starts sooner and delivers partial results. Two workers can share small JPEG and embedded RAW batches. Expensive thumbnails run serially.
2. Navigation predicts a repeated row stride as well as neighboring photos. After 150 ms, idle readers fill nearby rows in the scroll direction and some in reverse. The tile budget is 24 MiB. After 750 ms a separate pass prepares distant thumbnails on disk, without uploading those textures. It walks the current list in small batches, skips edited photos, limits speculative work under pressure and respects cache exclusions. A cancellation can leave individual items for demand loading.
3. Develop can show an existing matching preview or thumbnail until the editable render is available. The placeholder is read-only. It is suppressed for a mismatched selection, version or recipe where appropriate.
4. A bounded decoded-source cache allows revisiting photos across formats. At most two entries, 288 MiB, 60 seconds. Above 385 MB, only the newest may receive a short grace period up to 10 seconds, with eviction at 450 MB. Identity, file changes and sensor settings matter.
5. Codec paths include HEIC thumbnail downsampling before RGB conversion, reduced AVIF allocations, a conditional Windows WebP path and a quicker Bayer DNG fallback. Decode speed still varies widely by camera and file.

## Grid and scroll

The [scroll test](scroll.csv) used 500 numbered local RAW copies, 498 from a single session plus two samples. Each step requested 24 thumbnails in six columns with 500 ms between completed screens. Forward runs, reversals, a long jump and a return to the beginning were included. This worker test uses the real thumbnail queue and a test graphics context. It excludes screen presentation and disk caching. The no-prediction pass ran first, so OS caching may favor the second pass.

Across 18 transitions after the initial screen, ready positions went from 100/432 to 382/432. Complete screens went from 4 to 15. Mean wait to fill missing positions fell from 256 to 44 ms. The longest wait was still 401 ms. Both long jumps were beyond the nearby prediction range. The disk sweep is separate and its end-to-end benefit for those jumps has not been measured. The worker memory column excludes a native window and accumulates allocations across both passes.

On 34 mixed files the grid worker delivered the first tile in 38.3 ms and all tiles in 948 ms. A new grid with the disk cache populated took 4.7 ms and 17.1 ms respectively. All 34 produced valid tiles. The separate [format data](formats.csv) measures tile plus reusable preview, immediate reuse, editable source load and CPU render at 1920 pixels. These are individual samples, not format averages.

## Native application

The [native runs](native.csv) used the previous performance ZIP and the new local release with isolated profiles. Each pair opened a new profile, then restarted with that disk cache. The build order was reversed on repetition. Profiles 1 and 6 are new mixed, 2 and 5 previous mixed, 3 and 8 previous session, 4 and 7 new session. All visits succeeded. The measurement ends at foreground delivery. The CSV also records the time through two presentation passes and process working set in decimal MB. Neither measurement includes remote display latency.

| Dataset and profile | Previous median, ms | New median, ms | Previous p95, ms | New p95, ms | New peak MB |
|---|---:|---:|---:|---:|---:|
| 500 RAW fresh | 19.09–19.12 | 20.40–20.48 | 40.97–41.81 | 42.59–44.51 | 339 |
| 500 RAW reopened | 1.25–1.32 | 1.01–1.21 | 1.72–1.81 | 1.56–1.73 | 324 |
| Mixed fresh | 2.22–4.49 | 10.07–12.54 | 264.69–268.46 | 156.32–159.01 | 464 |
| Mixed reopened | 1.10–1.10 | 1.42–1.43 | 1.82–3.22 | 1.84–9.97 | 322 |

The typical 500-photo cached visit improved. The fresh pass regressed by about 1.3 ms. In the 34-file mix, the slowest group improved on a fresh cache, while typical visits slowed. Peak memory exceeded 400 MB in both builds on a fresh mixed profile. New mixed runs ended below 298 MB. Remote warm outliers of 165–192 ms on two disk hits did not repeat in the quiet runs. Repeated full-window measurements are needed to separate scheduling, cache behavior and display stalls.

## Develop

Same decoded source, same default render at 1600 pixels. Both passes produced identical pixels. Checks also rejected a changed file stamp and a cache hit after forced memory trimming. The measurements exclude the provisional Browse image, UI presentation and time spent away from Develop. Reuse depends on available memory, unchanged settings and the cache lifetime.

| Sample | First decode and render, ms | Cached source and render, ms |
|---|---:|---:|
| Nikon Z f NEF | 2718 / 2794 | 132 / 131 |
| HEIC | 266 / 264 | 154 / 151 |
| JPEG | 197 / 200 | 131 / 131 |

The 34 samples cover 33 extensions. Source loading still exceeded four seconds for 3FR and FFF. The DNG preview sample took 117 ms versus 277 ms in the prior quiet set. WebP took 231 ms versus 219 ms. The optional scaled decoder is environment-dependent. Do not extrapolate these single samples to all variants.

## Import through export

Five [optimized production pipeline trials](fastbridge.csv) each started with eight local RAWs totaling 121.7 MB, a new destination, and FastBridge disk caching disabled. Median verified import took 551 ms. Eight previews took 229 ms, with 0.8 ms for repeat memory access. Full-size edited JPEG export took 7.935 s (7.776 to 8.086 s) and reached 1,047 MB sampled peak. The recipe used +0.50 EV, auto white balance, an S curve and blue shadow grading at JPEG quality 90. All 40 imports matched their sources. All 40 outputs decoded and matched across runs and against the prior quiet set after excluding only ICC creation time. No USB transfer was measured.

## Method

The [admission log](idle.csv) gives mean and maximum CPU and disk activity over the preceding 15 one-second samples. Thresholds were 5% mean and 10% peak for both. System file caching stayed enabled. Bridge was open but no Adobe actions were performed during the quiet trials. GPU load was not recorded. The system was connected remotely. These are engineering measurements, unsuitable for advertising a win over Bridge.

For short runs the rolling admission windows can overlap the preceding trial. Workloads ran serially. The second Develop group was repeated after a separate quiet interval. Tests passed with 643 ordinary release checks, plus opt-in fixtures run separately.
