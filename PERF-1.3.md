# FastBridge 1.3 browsing performance

See the [release comparison](#windows-x64-release-comparison) for the latest results. Intermediate measurements document earlier experiments.

## Protocol

On Windows, keep both binaries named `fastbridge.exe` in separate directories. See [Windows preview read overlap](benchmarks/studio/README.md#windows-preview-read-overlap) for the observed memory difference between identical binaries with different filenames. Run the two native desktop binaries on the same display, drive and power plan. Keep the GPU backend, driver and window size fixed. Pause other builds and bulk transfers for the comparison. Record any background load. Never compare a virtual desktop to a physical display as if they were the same setup.

The harness starts a new process for each pass. It builds 2,048 sorted paths in a temporary directory under target from five checksum-verified public RAW fixtures. The ARW, NEF, ORF, CR2 and DNG captures repeat as hard links to isolated copies. Every pass makes 256 selections in eight blocks of 32 across the folder. A trial fails on missing selections, changed inventory, unavailable memory metrics or an incomplete process.

Each build gets a separate empty app profile for every round. A second launch immediately reopens the folder with that profile. The operating system's file cache is left alone. Some images may still require rendering after reopening because disk cache writes are asynchronous. Prefetch means total cache counters can exceed visits. Five paired rounds alternate the build order. The application opens real windows and closes them after each pass.

The harness covers browsing with no edits. It exercises folder indexing, thumbnails, prefetch, disk cache, GPU upload and presentation. It does not measure large collections of unique sensor files, mask rendering, VRAM, edit history retention or time from process launch to the first painted grid. Those require separate workloads.

## Reproduce

From the checkout root, ensure the five samples in samples.csv are available by running `python .github/fixtures.py` or `python3 .github/fixtures.py`. Use a filesystem that supports hard links. Keep the binaries and their native libraries intact. The harness requires only Python 3.11+ and the standard library. The output contains executable hashes and metrics without photo paths.

Windows x64 and ARM64, using the matching native build in each directory:

```powershell
python tools/perf13.py C:\baseline\fastbridge.exe C:\candidate\fastbridge.exe | Tee-Object target/perf13-paired.csv
python tools/perf13_summary.py target/perf13-paired.csv
```

Linux x64 and ARM64, from a native graphical session:

```sh
python3 tools/perf13.py /opt/baseline/fastbridge /opt/candidate/fastbridge > target/perf13-paired.csv
python3 tools/perf13_summary.py target/perf13-paired.csv
```

Omit the candidate path for a standalone reference. For a longer session, add `--visits 2048`. Use the same visit count on both builds. A real archive can be checked separately with `benchmark.py` if desired.

## Reading the results

- Times are in milliseconds. Scan measures the in-app folder scan. Ready measures selection to foreground delivery. Visit also includes two presentation passes. Report the median of per-pass medians and the median of per-pass 95th percentiles.
- Memory values use decimal MB. Report the largest peak across passes. On Windows this is the process peak working set as of the last selection. The private column is the highest sampled private commit. On Linux the corresponding metrics are VmHWM and RssAnon. Private commit and anonymous resident memory are different quantities.
- The target is approximately 400 MB while browsing. Investigate repeatable median or p95 increases over 5% against the baseline. Check disk hits and system load before assigning a cause to timing changes.

## Hardware coverage

Windows 11 Pro x64, Ryzen 5 PRO 5650GE with integrated Radeon graphics, 32 GB RAM, 3840 × 2160 desktop. The local Ubuntu instance is WSLg on the same x64 machine. A native Linux x64 desktop, Windows ARM64 and Linux ARM64 remain unmeasured.

## Initial Windows reference

The published 1.2.2 x64 portable executable completed 2,560 visits over five fresh and five reopened passes. This standalone run establishes the range before the paired test. Its SHA-256 is `4ed03c99cbc97e946cbd0fdd8d6f13ca4dca17111c3d1ea5a69d596e4d88fb0d`.

| Cache | Scan | Ready p50 / p95 | Visit p50 / p95 | Peak MB | Private MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Fresh | 104.23 | 10.53 / 33.77 | 17.85 / 41.45 | 290.66 | 301.71 |
| Reopened | 82.83 | 3.12 / 42.41 | 10.62 / 49.00 | 290.45 | 289.98 |

Reopened disk hits ranged from 62 to 194 per pass. The timing variability is important when interpreting a single run.


## Intermediate Windows x64 paired test (7e436d45)

The 1.3.0 candidate completed all 2,560 selections, as did 1.2.2. The baseline was extracted from the published ZIP. Both test directories used the same DLL, Lensfun profiles and portable marker. Each build used a separate profile per round. See the [twenty pass records and executable hashes](tools/perf13_windows_x64.csv).

| Build | Cache | Scan | Ready p50 / p95 | Visit p50 / p95 | Peak MB | Private MB | Median disk hits / rendered |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1.2.2 | Fresh | 131.53 | 12.278 / 35.439 | 21.039 / 44.993 | 276.58 | 287.97 | 0 / 259 |
| 1.3.0 candidate | Fresh | 127.89 | 12.105 / 37.039 | 21.009 / 45.025 | 276.12 | 288.21 | 0 / 259 |
| 1.2.2 | Reopened | 86.74 | 5.656 / 11.836 | 12.927 / 19.901 | 270.07 | 253.98 | 257 / 0 |
| 1.3.0 candidate | Reopened | 84.61 | 5.742 / 12.545 | 12.815 / 20.823 | 271.36 | 264.99 | 247 / 13 |

Peak working set stayed below 277 MB in the paired trials. The median full visit changed by less than 1% in both states. Reopened visit p95 increased 4.6%. Reopened ready p95 increased 6.0%, crossing the investigation threshold. It was higher for the candidate in all five pairs.

The two slowest reopened candidate passes each had at least 32 additional renders and reached visit p95 of 31.48 and 42.95 ms. The two candidate passes with 257 disk hits reached 19.45 and 20.82 ms. Cache coverage explains some timing variability but the measurements do not establish its cause. Recheck cache write completion and selection-to-delivery latency on a larger archive and on other hardware. These observations apply to the exact binaries in the CSV.

## Intermediate encoder Windows x64 paired test (92d422ca)

The optimized encoder build completed 2,560 selections, alongside another 2,560 in the published 1.2.2 reference. The [full results](tools/perf13_windows_x64_final.csv) include all five pairs. Read this run independently of the earlier experiment because timings shifted on both builds.

| Build | Cache | Scan | Ready p50 / p95 | Visit p50 / p95 | Peak MB | Private MB | Median disk hits / rendered |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1.2.2 | Fresh | 136.028 | 11.304 / 31.670 | 18.6285 / 40.339 | 276.27 | 287.85 | 0 / 258 |
| 1.3.0 encoder | Fresh | 133.710 | 12.708 / 33.691 | 19.5805 / 44.745 | 291.32 | 294.83 | 0 / 260 |
| 1.2.2 | Reopened | 78.110 | 2.878 / 5.153 | 7.782 / 10.873 | 270.93 | 256.75 | 256 / 0 |
| 1.3.0 encoder | Reopened | 78.011 | 3.112 / 11.642 | 10.104 / 20.029 | 276.98 | 282.88 | 246 / 10 |

The encoder build stayed below 300 MB peak working set and private commit. Median full visit time increased 5.1% fresh and 29.8% reopened. Reopened p95 increased 84.2%. The encoder build had a higher reopened median in four of five pairs. The faster scan did not compensate for slower visits.

Round three had 162 renders and only 97 disk hits on reopening the candidate. Its visit p95 reached 47.827 ms. Even among passes with complete disk coverage there was substantial variation. Both builds delivered faster reopened medians toward the end of the run. The data cannot isolate the cause. Investigate cache writes at shutdown, repeat under controlled system load and confirm on unique photos before claiming a browsing speedup.

## Windows x64 release comparison

The release build (0b096391) includes revised cache writer scheduling and header handling. It completed all 2,560 selections, alongside 2,560 in the published 1.2.2 reference. See the [five pairs of fresh and reopened measurements](tools/perf13_windows_x64_release.csv). Compare within this series because the baseline itself varied across experiments.

| Build | Cache | Scan | Ready p50 / p95 | Visit p50 / p95 | Peak MB | Private MB | Median disk hits / rendered |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1.2.2 | Fresh | 117.853 | 9.815 / 30.625 | 16.9945 / 37.451 | 273.92 | 284.14 | 0 / 259 |
| 1.3.0 | Fresh | 116.755 | 9.783 / 30.578 | 17.1285 / 38.773 | 276.89 | 285.77 | 0 / 260 |
| 1.2.2 | Reopened | 72.422 | 2.001 / 5.126 | 7.795 / 10.815 | 269.77 | 258.15 | 254 / 2 |
| 1.3.0 | Reopened | 70.398 | 1.639 / 4.986 | 7.755 / 10.727 | 261.55 | 244.89 | 257 / 0 |

Typical browsing speed was similar. Fresh full visits took 0.8% longer at the median and 3.5% longer at p95. Reopened visits were 0.5% faster at the median and 0.8% faster at p95. The improvement in median reopened preview delivery was larger at 0.362 ms (18.1%). The application still has to present the result, so that percentage applies only to delivery.

All five reopened 1.3.0 passes used disk cache without rendering additional previews. The baseline rendered 32, 5, 2, 0 and 0. Peak working set stayed below 277 MB. The small sample and repeated source images limit what these results predict about other systems and real archives. A trial against distinct RAW files on each target platform remains useful.
