# Excluded observations under uncontrolled load

These data are for diagnosis only. No speed or comparative memory claims can be made from these runs. Only the overlapping preview workload is a confirmed stress case. The quieter runs have no verified idle baseline.

## Local Windows trial

Windows x64, Ryzen 5 PRO 5650GE, 32 GB RAM. Bridge 2027 was already open, with Camera Raw 19.1. FastBridge used a local optimized 1.9.2 development build. Other desktop apps remained open. These are engineering measurements on one busy computer.

The eight files total 121,699,821 bytes. They cover Canon CR2, Nikon NEF including the Z f, Olympus ORF, Pentax DNG and Sony ARW. The edit is +0.50 EV, per-photo auto white balance, an S curve and blue shadow grading. Both apps export full-size JPEGs. Bridge used Custom Export quality 10 and FastBridge used 90. The encoders and sensor margins differ. The outputs total 35.61 and 37.90 MB respectively. Timing does not establish equivalent color or detail.

| Measurement in seconds | Bridge | FastBridge parallel |
|---|---|---|
| Local transfer | 0.67 to 0.78 | 0.66, 2.35, 1.31, 1.14 |
| First JPEG | 1.58, 1.39 | ~1.64, 3.27, 3.01, 2.71 |
| Eighth JPEG | 21.49, 20.62 | 11.58, 20.47, 16.94, 18.90 |
| First to last JPEG, median | 19.57 | 15.06 |
| Peak process working set during export, decimal MB | 2979, 3047 | 1018, 752, 960, 762 |

The first file can differ when rendering concurrently. Bridge starts at the automated Start Export request. FastBridge starts at batch preparation in the release test executable using the production renderer and scheduler. FastBridge first-file time is estimated by subtracting the first-to-last file timestamp interval from elapsed time. The shared first-to-last interval uses filesystem last-write timestamps on both sides, excluding startup. Bridge base working sets were already 2361 and 2563 MB. FastBridge export memory excludes the desktop UI. Do not market these figures as complete application or cold-start comparisons.

Bridge local paste was sampled until all bytes appeared. FastBridge includes scanning, new-file selection and verified import. All copies were checked byte for byte separately. Transfer speed needs attention. Neither test measures a USB camera. The two-step serial FastBridge reference took 60.02 and 62.34 s with a separate full decode for balance. Reusing the decode serially took 33.60 s. These paths are internal controls for the new feature. They do not measure an older shipped version.

## Native browsing and stalls

The Grid folder uses 512 paths linked to eight disposable RAW copies. This exercises the path cache while favoring the operating system file cache. Each FastBridge pass visits 128 entries. Each pair starts in an isolated profile, then opens the same folder in a new process with the preview cache retained. The CSV build label baseline refers to the tested FastBridge binary. The binary hash is recorded in grid.csv.

| Pass | Folder scan ms | Preview ready p50 / p95 ms | Visit p50 / p95 ms | Worst visit ms | Visits over 500 ms | Peak MB |
|---|---:|---:|---:|---:|---:|---:|
| Fresh during Bridge generation | 812 | 157 / 2399 | 411 / 3192 | 3746 | 59 | 336 |
| Reopened after stress | 91 | 9 / 41 | 38 / 125 | 195 | 0 | 322 |
| Fresh, unverified | 35 | 54 / 233 | 152 / 415 | 565 | 3 | 331 |
| Reopened, unverified | 18 | 6 / 16 | 20 / 35 | 69 | 0 | 322 |

Bridge displayed all 512 entries and a filled visible viewport by the first captured screen at 4.46 s. It continued to report generating previews after two minutes. Its existing process started at 2585 MB and reached 4171 MB during the grid test. Navigation away interrupted background generation. FastBridge measured preview delivery and a two-frame visit internally. There is no comparable Bridge per-photo timer in this run. Do not divide the screen capture time by the FastBridge scan time. The stress run includes competing workloads and does not isolate a cause.

Repeat with `python tools/perf13.py target/release/fastbridge.exe --folder GRID_FOLDER --rounds 2 --visits 128 --trace NEW_TRACE.csv`. Use a separate busy pass and wait until the competing process is idle for the reference. Record task completion and error counts alongside latency.
