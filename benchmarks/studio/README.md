# First Studio browsing checkpoint

Windows x64 release builds, 1.9.1 (b29fa85) and a development snapshot during the 1.9.2 work. Exact executable hashes are in preview.csv. This preview predates the final layout, curve and guidance changes. Run `python tools/perf13_summary.py benchmarks/studio/preview.csv` from the repository root.

Five alternating rounds per build. Each pass visits 256 selections in a folder with 2,048 paths made from hard links to five public RAW samples. Fresh refers to the application cache. The OS may cache file data. This exercises repeated decoding and cache retrieval with limited camera diversity. Times are medians across rounds in milliseconds, memory columns are maxima in MB.

| Build | Cache | Scan | Ready p50 / p95 | Visit p50 / p95 | Peak working set | Peak private |
|---|---|---:|---:|---:|---:|---:|
| 1.9.1 | Fresh | 113.45 | 53.88 / 75.72 | 65.83 / 131.31 | 333.57 | 297.93 |
| Studio | Fresh | 107.61 | 52.24 / 81.29 | 64.76 / 119.64 | 332.83 | 304.87 |
| 1.9.1 | Reopened | 84.50 | 9.82 / 13.07 | 19.24 / 201.83 | 322.17 | 292.11 |
| Studio | Reopened | 84.91 | 9.86 / 16.61 | 19.04 / 26.19 | 323.13 | 301.03 |

Typical visits were similar. Both builds had individual reopened rounds above 200 ms at p95. Studio's ready p95 increased in both states. Investigate on a diverse folder before attributing a speed change. These measurements cover a single Browse window only and exclude GPU allocations.
