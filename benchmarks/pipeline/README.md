# FastBridge speed benchmarks against Bridge

[Large-folder and jump measurements](remote03/README.md) include remote observations for 1.9.3.

See the [session and preview trials](quiet02/README.md), [remote Bridge observations](quiet02/remote.md) and [earlier quiet runs](quiet01/README.md). No clean paired baseline has been validated yet. Previous observations are in [excluded diagnostics](diagnostics/README.md). Never aggregate them with speed results.

## Admission rules for every speed and memory comparison

- Run one foreground workload at a time. Use the same computer, power mode, screen, storage, files, preview settings and equivalent output settings. Record versions and cache state. Let background preview generation, sync, indexing, compilation and other jobs finish.
- Before **each** run execute `./tools/quiet-precheck.ps1` from the project root on Windows. The starting thresholds are 15 consecutive one-second samples, CPU and disk each averaging at most 5% with peaks at most 10%. Defer on missing telemetry or failure. Check GPU and background queues separately.
- Monitor background processes during the timed interval. Exclude an interrupted pair, log the reason and repeat both sides. High resource use by the workload itself is valid. Retain slow valid trials.
- Alternate Bridge and FastBridge order across at least five valid pairs per scenario. Include Camera Raw for Develop. Separate fresh profiles, warmed caches and cold OS starts. Compare equivalent actions and finish events in both shipping applications. Keep engine-only timings separate.
- Record individual trials, median, spread, first useful result, p95 interaction latency, peak and retained process memory, output checks and failures. Withhold speed ratios when coverage or timing boundaries differ.

## Stress tests

Store stress results separately under stress/ with the competing workload recorded. Test responsiveness while importing and exporting, overlapping preview generation, memory pressure, interrupted transfers and long sessions. Report stalls, recovery, errors and data integrity separately. Never include these runs in speed results.

## Engineering reproduction only



1. Use a fresh private trial folder. Put disposable copies in Card with stems F01 through F08 and original extensions. In Bridge copy them to an empty Bridge subfolder. Measure the paste independently. Place recipe.xmp alongside each copied RAW renamed to its stem. Check settings in Camera Raw. In Bridge select only RAW files and use File > Export to > Custom Export with original location, unique names, 100% scale and quality 10. Run batches sequentially. Keep metadata for validation.
2. Set FASTBRIDGE_TRIAL to the absolute trial folder, GRAINSTRIDE_NO_DISK to 1 and run `cargo test --release --locked --offline eight_raw_pipeline -- --ignored --nocapture`. FASTBRIDGE_FUSED_FIRST reverses run order. FASTBRIDGE_FUSED_ONLY skips the separate-decode reference. FASTBRIDGE_TRIAL_SERIAL forces one worker. Leave optional switches unset to disable them.
3. Run `python tools/check_pipeline.py TRIAL_FOLDER`. It checks imported copies, JPEG boundaries, Adobe XMP recipe fields and deterministic FastBridge output across runs except the ICC creation timestamp. The Rust test decodes every FastBridge output. Use a new folder for a new build.

## Clean comparison queue

- Launch, first visible grid, sequential browsing and repeated visits on RAW, mixed and HEIC folders.
- Camera and card import, duplicate detection and verified copy, each timed separately.
- First and repeated Develop open, 100% zoom, adjustment feedback, masks, batch sync and return to the edited browser preview.
- Web and full-size exports with identical edit intent. Record first and last file completion.
