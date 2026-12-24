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

## Paired RAW and JPEG browsing

Windows x64 release builds from 8473339 and the JPEG header change. The viewer uses the camera JPEG for unedited pairs. The new path avoids a second full copy of the compressed JPEG when reading metadata for scaled previews. The source folder contained 464 pairs and one single image. The median JPEG size was 15.67 MB and the median first scan header ended at 0.084 MB.

Five alternating rounds per build and sequence length. Each round used a fresh FastBridge profile followed by a reopened pass. Windows file caching and other machine activity were uncontrolled. The benchmark checks the source inventory, order and number of successful visits. Timings below are medians of the per-run median and 95th percentile in milliseconds. Peak is the largest process peak working set sampled during visits in decimal MB. These measurements cover navigation after GPU initialization. They exclude Develop.

| Visits | Cache | Median before / after | 95th before / after | Peak MB before / after |
|---|---|---:|---:|---:|
| 64 | Fresh | 85.40 / 88.93 | 132.20 / 132.87 | 397.86 / 346.38 |
| 64 | Reopened | 4.62 / 4.60 | 10.05 / 9.83 | 322.90 / 322.93 |
| 128 | Fresh | 93.79 / 88.59 | 157.05 / 129.88 | 414.59 / 357.81 |
| 128 | Reopened | 6.74 / 6.04 | 10.22 / 9.85 | 323.77 / 321.58 |

Every fresh pass used less peak memory with the change. Median navigation time varied in both directions. The first 128-visit baseline round was unusually slow. A general speed advantage remains unproven.

See [64 visits](paired-64.csv) and [128 visits](paired-128.csv) for the measurements and binary hashes. To repeat on a local paired folder, run `python tools/perf13.py BEFORE AFTER --folder FOLDER --pairing on --rounds 5 --visits 128` and repeat with 64 visits. Results depend on the files and hardware.

## Develop brush redraw

On Windows x64 with a Ryzen 5 PRO 5650GE and Rust 1.100.1, the [five alternating trials](brush.csv) compare 5ea5fe6 with the same test added against prepared brush geometry. Each cell reports the median of five runs in milliseconds. Each run starts with eight short strokes including erasers and 64 vertices per layer. A new stroke on the first layer forces simplification as points arrive. The second layer, when present, is additive.

| Layers | Median before / after | 95th before / after | Release before / after |
|---|---:|---:|---:|
| 1 | 3.942 / 0.679 | 5.605 / 1.145 | 51.048 / 11.031 |
| 2 | 7.607 / 0.901 | 10.686 / 1.361 | 97.603 / 13.086 |

Set `FASTBRIDGE_BRUSH_BENCH=1` and run `cargo test --release --locked brush_frame_updates -- --nocapture`. For the baseline, copy the same brush_frames.rs test module into the older checkout and register it in advanced.rs under cfg(test). Alternate which executable runs first. The test drives 100 pressed frames plus a separate pointer release through egui on a 720 by 480 canvas. It checks each mask texture update at 144 pixels on the long edge during movement and 512 on release. Timing ends when the CPU has prepared the texture delta. It excludes GPU presentation, image decoding, connected selections, the rest of the editor and hardware input latency. Long strokes covering the whole canvas can benefit less from bounds checks.

A separate test compares 48,471 coverage samples with the scalar renderer bit for bit across three aspect ratios, including erasers, per-stroke feather and flow, colour affinity, inversion and repeated points.

### Native brush overlay check

Run `python tools/brush_trial.py target/release/fastbridge.exe --size normal`
and repeat with `small` and `compact`. Each launch opens a temporary copy
of one of the five RAW fixtures in Develop with eight existing strokes,
including erasers. The test simulates focused input, paints a ninth stroke
along a sine wave and waits for a screenshot before injecting each next
position. It verifies active painting throughout, nine strokes after release
and unchanged source bytes with no extra files in the photo folder.

Windows x64, DX12, one run per camera and requested window size. Each cell
gives the 95th of 100 ordered input-to-screenshot times in milliseconds.
The first event includes the press. The release is measured separately.

| Window | Olympus ORF | Canon CR2 | Nikon NEF | Pentax DNG | Sony ARW | Release range (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1440 x 870 | 16.97 | 16.70 | 16.84 | 16.83 | 16.59 | 20.87 to 23.93 |
| 960 x 600 | 13.65 | 13.21 | 13.42 | 13.51 | 13.64 | 17.65 to 22.80 |
| 760 x 420 | 10.02 | 9.83 | 10.37 | 11.06 | 10.66 | 11.30 to 12.28 |

Compare a 5 x 5 pixel patch offset from the white crosshair with the same
location before pressing. The red channel minus the average of green and
blue must increase by more than 12 levels for at least 90 positions per
photo, both live and on the released frame. Across 1,500 positions, 1,497
passed live and 1,497 after release. Colour and cursor edges can affect
this check. It detects a missing overlay but does not certify every pixel.

The observed p95 values were below 33 ms on this fixture. This measures a
serial input and readback loop after RAW loading. High-rate hardware input,
physical presentation latency, touch, pen pressure and OS focus behaviour
require separate tests.

### Variable pressure through the native editor

Add `--pressure` to the native brush trial above. The harness injects
touch events before their corresponding pointer events with sinusoidal
force from 0.6 to 1.0, followed by zero on release. It checks that both
4% and 6% radii survive simplification within the same stroke. At compact
sizes a 5 by 5 patch can overlap the shrinking tip outline. For pressure
runs with a preview shorter than 220 points, sample four 2 by 2 patches
around the crosshair using the same red threshold. The original single
patch detected only 88 of 100 live Pentax positions at 760 x 420 but all
100 after release.

Windows x64 DX12, one trial per size per camera. Across the five RAW
fixtures, 1,500 of 1,500 live samples and 1,498 released samples passed
the colour check. The two misses after release were on the Olympus image.
These inputs exercise the application event path, excluding hardware
support for force reporting, physical pen latency and panel scan-out.

| Window | Minimum to maximum per-photo p95 (ms) | Release range (ms) |
| --- | ---: | ---: |
| 1440 x 870 | 16.76 to 17.72 | 27.21 to 30.98 |
| 960 x 600 | 12.63 to 13.35 | 24.06 to 26.77 |
| 760 x 420 | 10.46 to 10.73 | 11.83 to 14.50 |

### Photo updates during a brush gesture

Use `python tools/brush_trial.py target/release/fastbridge.exe --pressure`
and repeat with `--exposure` to apply a local exposure adjustment. Use
`--size compact` for the laptop check. The worker trace counts full photo
preview renders, including initial load. A separate counter tracks changes
to the editor's displayed photo buffer while the button is down. It uses
weak references and does not retain prior pixels. The test waits for the
final preview to match the released recipe at settled resolution. Overlay
checks still compare screenshots. Buffer changes do not count physical
display refreshes or measure panel latency.

On Windows x64 DX12, the five public RAWs each took 102 photo renders on
30935f3 for a 100-position pressure stroke without adjustments. The revised
editor used one per photo. The slowest per-photo p95 for input through
screenshot delivery fell from 17.58 to 14.62 ms in this comparison. With
exposure enabled, an intermediate build with the same counters but strict
recipe matching accepted only zero or one photo updates during each drag.

| Final check | Photo renders | Live photo buffer updates | Slowest p95 (ms) |
| --- | ---: | ---: | ---: |
| 1440 x 870, overlay only | 1 | 0 | 14.62 |
| 1440 x 870, exposure | 71 to 76 | 67 to 72 | 18.45 |
| 760 x 420, exposure | 39 to 43 | 35 to 39 | 10.76 |

Ranges span five files in one run per row. Faster overlay callbacks on a
small window give the asynchronous worker less time per gesture. Each
position waits for screenshot delivery, so these are workload observations,
not a hardware frame-rate estimate. Intermediate previews retain their
actual recipe. They cannot satisfy Done or the Browse handoff for a later
edit. Subtract and intersect components of adjusted masks still invalidate
the photo even if their own adjustments are neutral.

### Interrupting an exposure stroke and returning to Browse

Run `python tools/brush_trial.py target/release/fastbridge.exe --pressure --recovery`
with `--size normal`, `--size small` and `--size compact`. Recovery enables
local exposure and uses a separate temporary profile for each RAW copy.
The harness checks the following in a native window using simulated input.

1. Paint over the eight existing strokes and wait for a settled preview.
   Ctrl+Z must remove one stroke and visibly change the unproofed pixels.
   Ctrl+Y must restore the exact recipe and every settled pixel.
2. Start another stroke. Press Enter and Ctrl+S at different points with
   the pointer held. Neither should save or launch Export. Press Escape,
   release the pointer and wait for the full preview. Check the recipe,
   both history stacks and pixels against the state before this stroke.
3. Press Enter for Done. Read the persisted recipe back from the temporary
   database. Check that Browse immediately has the adjusted photo, with
   identical pixels after applying the Browse size limit. Verify the input
   file hash and that the photo folder contains only the original copy.

Windows x64 DX12 passed all 15 combinations of the five RAW fixtures and
three window sizes. The slowest per-photo p95 during the first stroke was
17.78 ms at 1440 x 870, 13.96 ms at 960 x 600 and 10.51 ms at 760 x 420.
The second interrupted stroke uses simulated pointer input, without pen
force. This check covers in-process return to Browse and a database read,
not a new process or a physical pen.

### Refinement after releasing the brush

On the same Windows x64 machine, seven alternating runs of the brush frame test compared 7ea80ee with row-parallel overlay refinement. Each run uses 100 simulated updates, one release and eight existing strokes per layer, including erasers. The [individual measurements](brush-refinement.csv) are in milliseconds. Values below are medians across the seven runs.

| Layers | Live median before / after | Live p95 before / after | Release before / after |
| --- | ---: | ---: | ---: |
| 1 | 0.633 / 0.595 | 0.780 / 0.737 | 9.849 / 5.470 |
| 2 | 0.828 / 0.801 | 1.050 / 1.012 | 12.422 / 6.094 |

Live updates retain the same 144-pixel limit and run on one thread. At 65,536 overlay pixels and above, the refined pass divides rows between at most four threads including the caller. Each writes directly to a separate region of the existing texture buffer. The histogram combines per-band integer totals. A regression test compares every pixel and bin for two, three and four bands against a scalar pass on odd, square and very small grids.

In one additional run per build, the five-camera foreground test produced median release times of 18.14–19.86 ms before and 12.28–13.75 ms after with texture matching off. With texture matching on, the ranges were 19.10–23.56 and 13.22–15.38 ms. These measurements end at CPU texture preparation. Physical input, GPU upload and monitor presentation remain unmeasured.

## Foreground selection

Windows x64, Ryzen 5 PRO 5650GE, release mode. Run `cargo test --release --locked foreground_camera_frames -- --ignored --nocapture --test-threads=1` with the five public samples in samples.csv. Each row is a single sequence of simulated gestures on a 540 by 360 logical canvas. Timings in milliseconds run from egui input processing through CPU texture generation after decoding. Each sequence includes seven live updates and five refined releases. A final tap must leave the mask unchanged without another texture upload.

| Source | Slowest live update | Median release | Slowest release |
|---|---:|---:|---:|
| Canon EOS 350D CR2 | 10.86 | 19.60 | 23.13 |
| Nikon D40X NEF | 10.39 | 18.51 | 19.81 |
| Olympus E-P3 ORF | 11.62 | 19.99 | 21.14 |
| Pentax K-7 DNG | 11.35 | 19.91 | 20.67 |
| Sony ILCE-7SM2 ARW | 10.70 | 19.92 | 20.61 |

The sequence draws a box, marks Keep, uses Alt to remove, resizes from a corner and redraws the box. It checks the fixed corner, stored coordinates, mark signs and final coverage at two seeds. The same coordinates are used for each camera. This checks interaction and computational cost. It does not evaluate subject outlines, full Develop rendering or physical display latency.

### Compact Develop check

Run the release executable with `--smoke` and a disposable folder containing a copy of reference-nef.png from the camera family test. Set GRAINSTRIDE_DATA_HOME and GRAINSTRIDE_CACHE_HOME to a new temporary directory, use it as the working directory and create a target subfolder. Set GRAINSTRIDE_SMALL_TEST=1 and GRAINSTRIDE_RAW_TEST=foreground for a 960 by 600 native window. Inspect target/editor.png. Repeat with GRAINSTRIDE_RAW_TEST=mask to see the layer list.

The Windows check found that the mask tint covered the Keep marker and some arrow glyphs rendered as squares. After the fix, the green plus, orange minus and four box corners were distinct, the Mask list button and shortcut hint read correctly and the filmstrip and Done controls remained visible. In the original mode a single Keep stroke covered only part of the building in this example. The current foreground smoke test enables Textured surface, which extends coverage across the windows and brickwork. Extra marks are needed for areas with different colours or separated edges. This check uses a reduced image and the application's own frame capture.

### Textured surface evaluation

Run `cargo test --release --locked foreground_quality_patches -- --ignored --nocapture` with the public RAW samples. The test maps 96 hand-labelled patches on the preview images to the decoded RAWs and measures selection weights at 25 points per patch. It uses a threshold of 0.5. Each photo has 300 interior and 300 background points within the box. Both modes use the same normalized box, one Keep stroke and one Remove stroke. These are development photos used while tuning the tool. They do not measure performance on unseen photos or boundary accuracy across a whole object.

| Subject | Interior selected, original / textured | Background selected, original / textured |
|---|---:|---:|
| Nikon building | 141 / 269 | 0 / 0 |
| Sony tree canopy | 75 / 300 | 0 / 150 |
| Olympus swan boat | 144 / 164 | 34 / 0 |
| Canon canal | 75 / 100 | 0 / 0 |
| Total | 435 / 833 | 34 / 150 |

On the canopy, a second Remove stroke on the crowd changed the textured result to 232 interior and zero background hits. Keep the original mode available because texture matching can cross into adjacent subjects. The new mode uses local contrast and the photographer's samples on a grid up to 384 pixels across. It refines a three-cell band using the original colours and reapplies marked pixels after smoothing. The option belongs to each foreground component. It adds no image analysis when the mask is absent.

On the same Windows x64 machine the `foreground_camera_frames` test with texture enabled recorded a maximum live CPU update of 21.03 ms and maximum release of 28.89 ms across all five files, including Pentax DNG. The 960 by 600 native frame check on the Nikon preview showed wider coverage of the facade. Some fine edges and the lower wall still need manual correction. The striped-panel test separately checks coverage, recipe reopening and exact equality of a native tile and the corresponding full-render crop.

## Browse with pointer preview inactive

Windows x64 release builds, same folder with RAW+JPEG grouping on, 465 visible entries and 128 visits per pass. Each build ran five rounds with a fresh application cache followed by a reopened pass. The OS file cache was uncontrolled. The builds ran at different times. Use tools/perf13_summary.py on each CSV for medians of the five per-pass percentiles and the highest sampled working set.

| Build | Cache | Visit p50 / p95 (ms) | Peak MB |
|---|---|---:|---:|
| [76a2272](browse-76a2272.csv) | Fresh | 87.90 / 140.26 | 357.76 |
| 76a2272 | Reopened | 6.02 / 10.66 | 323.89 |
| [618203b](browse-618203b.csv) | Fresh | 90.09 / 136.44 | 362.92 |
| 618203b | Reopened | 5.67 / 11.35 | 322.70 |

Both runs stayed below the 400 MB browsing target. The mixed latency changes need repeated interleaved runs before attributing a speed difference to the feature. Both runs used one window. Active pointer tracking, display presentation latency and physical dual-monitor behaviour remain unmeasured.

Separate tests exercise delayed JPEG companion reads, cancellation on rapid movement, release on pointer exit and locking a displayed frame via a simulated middle click. Pointer mode caps preview requests at 1024 pixels on the long side and waits 160 ms before starting a background read.

## Survey with a pinned reference and two 100% loupes

Windows x64, DX12, release build 00ed36e. The 960 by 600 native window opened 465 grouped photos from the same folder used for Browse timing. Survey pinned the first photo and opened a native loupe, moved to page two of 58, then opened a second loupe. The test cancelled Survey and checked the selection and restored Browse texture. It sampled the process working set in decimal MB. Peak is the lifetime high-water mark reported by Windows. The return column uses the first sample after cancellation.

| Entry path | At entry | Two loupes | Back in Browse | Peak at entry | Peak by return |
|---|---:|---:|---:|---:|---:|
| Grid, pass 1 | 273.58 | 346.84 | 329.58 | 282.24 | 478.54 |
| Grid, pass 2 | 273.50 | 339.02 | 321.51 | 282.09 | 479.08 |
| After a 2560px preview and full RAW decode | 418.29 | 434.00 | 473.03 | 662.57 | 662.57 |

The paired JPEGs supplied detail for these unedited photos. The native screenshots from the grid and RAW warm-up paths matched byte for byte. A separate mixed set of 17 entries included five RAW families, PNGs and a deliberately damaged JPEG. The damaged card showed Unavailable, both native RAW loupes rendered and the working set at capture was 391.34 MB. The mixed-set peak was 551.38 MB. The 400 MB target remains open for transient peaks and workflows involving full RAW development.

A separate 960 by 600 Windows grid run with 17 mixed entries including an unreadable JPEG showed both 100% loupes, the pinned reference and a readable Retry button on page two. Working set was 211.5 MB at entry, 267.4 MB with both loupes and 252.4 MB on return. The process peaked at 423.1 MB, above the soft target. All 17 input hashes were unchanged. Simulated input tests cover Retry and R after a missing file becomes readable. Physical drive reconnection remains unverified.

Run `python tools/survey_smoke.py target/release/fastbridge.exe --screenshot target/survey-check.png` with a fresh screenshot filename. The earlier test used 2,047 paths backed by five temporary copies of public RAW files and one damaged JPEG. On Windows x64 at 960 by 600, page 2 of 256 showed a pinned ARW, two 100% loupes and a Retry control for the damaged JPEG. Working set was 206.07 MB at entry, 267.13 MB with both loupes and 250.36 MB on return. The process peaked at 439.85 MB. All input paths, identities and contents were unchanged. These repeated fixtures exercise a large selection with limited file diversity.

The extended check uses 2,049 RAW paths and one damaged JPEG. Pinning
the first photo leaves a single candidate on page 257. After capturing
page two, the check enables Follow selection and injects End, Delete,
Backspace and G through the native input hook. It requires both native
patches to be ready after each transition and verifies the active candidate,
pin, page, removal count and return to the original Browse selection.
Source identities and hashes must match on exit.

On Windows x64 at 960 by 600, working set measured 203.95 MB at entry,
269.01 MB with both loupes on page two, 281.00 MB after switching to
Carousel and 259.24 MB back in Browse. Full detail decoding briefly
peaked at 439.71 MB. The screenshot showed a warmer DNG loupe than its
embedded preview. Investigate colour consistency separately from navigation.
These synthetic keys do not validate physical pen or touch behaviour.

### Unedited RAW detail colour

The Pentax K-7 DNG exposed a strong orange cast in the 100% loupe.
Full-resolution LibRaw output now requests as-shot white balance, disables
automatic brightening and uses the sRGB transfer. This applies to 8-bit
full decodes, including RAW fallback when there is no usable embedded
preview. It leaves embedded JPEGs, saved edits and linear exports alone.

The extended `decode::unchanged_pixels` test samples every 101st channel
in the native image and compares it with neutral 16-bit linear RGB after
the sRGB transfer and rounding to 8 bits. Both paths use LibRaw. This
tests consistency within FastBridge, without establishing absolute colour
accuracy, a match to another editor or equivalence to a camera JPEG.

| Public sample | Mean absolute channel difference out of 255 |
| --- | ---: |
| Canon CR2 | 0.280 |
| Nikon NEF | 0.172 |
| Olympus ORF | 0.242 |
| Pentax DNG | 0.126 |
| Sony ARW | 0.315 |

On the 960 by 600 Survey capture, the DNG loupe interior averaged RGB
218/137/22 before and 121/101/85 after. The camera preview at the same
approximate point averaged 149/120/97. The loupe is still darker. The final
2,050-entry pass measured 287.11 MB after the Carousel switch, 447.68 MB
peak and 265.63 MB on return to Browse.

A separate automated test uses simulated touch and keyboard input with two 200% loupes. It retries an unavailable detail while the file is absent, provides a readable file, then presses R and checks the pinned reference, shortlist, active candidate, zoom and normal click-to-close behaviour. This does not establish physical display or removable drive behaviour.

To reproduce, use an isolated data and cache profile with a writable target directory. Set GRAINSTRIDE_SMALL_TEST=1 and GRAINSTRIDE_DESK_TEST=survey and run fastbridge --smoke on a disposable folder with at least eleven visible entries. Use readable photos in the first two positions and the tenth position. Set GRAINSTRIDE_SURVEY_FROM_GRID=1 for the grid path or leave it unset for the full RAW warm-up. The fixture writes target/survey.png locally and emits survey-entry, survey-two-loupes and survey-back-in-browse metrics. Keep captures private when using personal photos. These observations cover rendering and navigation through the native application on one machine. Pen, touch, physical focus changes and mixed-DPI displays require separate verification.

### Touch release in Survey and Carousel

Run `cargo test --release --locked gestures_test`. The Review UI receives
synthetic contacts and matching pointer events at 910 x 512 and 1920 x 1080
logical points. A drag moving down 72 points before finishing 96 points
left used to hide the photo. The release now advances once and leaves the
shortlist intact. The same test covers a move and release delivered together
without an earlier drag frame. In Survey the pinned reference stays on the
next page. A separate drag over its loupe moves the detail view through the
last contact position without changing pages. Physical touch and pen testing
remains outstanding.

### Native JPEG regions for Survey

Repeated the same 960 by 600 grid route with two unedited Sony JPEG companions. Windows requests at most 1024 by 1024 pixels from WIC. Linux uses libjpeg with one full-width scanline plus the output patch. Both retain the compressed input during decoding. Edited images, unsupported JPEG encodings and RAW sources use the previous full-image route. EXIF orientation is inverted before requesting the rectangle. Colour conversion and display orientation apply to the patch.

| Entry path | At entry | Two loupes | Back in Browse | Peak at entry | Peak by return |
|---|---:|---:|---:|---:|---:|
| Grid, pass 1 | 282.73 | 353.37 | 336.45 | 291.12 | 356.99 |
| Grid, pass 2 | 277.98 | 348.75 | 331.82 | 286.56 | 352.35 |
| Mixed RAW after warm-up | 369.16 | 382.73 | 425.84 | 491.41 | 542.82 |

The grid peak fell by about 26% across the two runs. Working set with both loupes already visible was slightly higher. The initial prototype peaked at 481.32 MB because the files had 31,599 and 26,442 trailing zero bytes respectively. Removing only trailing zeros before checking for the final JPEG end marker allowed both files through. Tests include a zero-padded truncated scan, all eight EXIF orientations and an embedded Adobe RGB profile. The two grid PNGs and the separate mixed RAW capture matched their respective pre-change PNGs byte for byte. This verifies those frames only. The mixed RAW route still exceeds 400 MB. Release test compilation ran concurrently with these checks, so these runs support no latency claim.

## Reopening previews under CPU load

On Windows x64, the previous preview writer ran below normal CPU priority. The bounded queue could fill while a compiler was busy. The viewer then skipped writing some previews and had to render those photos again after reopening. The writer now retains the default scheduling priority. It still uses nonblocking sends with eight waiting slots and a 25 MiB byte limit.

Two three-round series ran alongside local release test compilation, on the same 465-photo folder with pairing on. Each round visited 128 photos and reopened those 128 with the same profile. Times are medians of the per-round visit percentiles. Memory is the highest process working set in decimal MB. Compiler load varied and was not synchronized, so the numbers describe these runs only.

| Writer | Skipped writes by round | Reopened renders | Reopened visits over 50 ms | Fresh p50 / p95 ms | Reopened p50 / p95 ms | Peak fresh / reopened MB |
|---|---|---:|---:|---:|---:|---:|
| Below normal | 0, 14, 22 | 36 / 384 | 21 | 132.24 / 352.55 | 7.82 / 135.53 | 419.20 / 343.27 |
| Normal | 0, 0, 0 | 0 / 384 | 2 | 99.91 / 290.70 | 8.67 / 20.29 | 395.21 / 322.42 |

All 21 slow reopened visits with the original writer involved rendering. The two remaining outliers with normal priority were disk hits. The median reopened visit rose slightly in the second series. CPU load can still cause delays and these measurements do not establish an upper bound.

Five alternating rounds per build without a concurrent FastBridge compilation used the same folder and trace settings. Both writers served all 640 selected reopened previews from disk with no visit over 50 ms. The candidate improved the median in this run, but its fresh p95 and fresh peak were higher. Investigate variation in cold reads before drawing a general speed conclusion.

| Writer | Fresh p50 / p95 ms | Reopened p50 / p95 ms | Peak fresh / reopened MB |
|---|---:|---:|---:|
| Below normal | 91.32 / 136.48 | 5.34 / 10.24 | 368.90 / 321.98 |
| Normal | 87.80 / 167.36 | 4.96 / 10.03 | 392.25 / 321.07 |

For an opt-in diagnostic run use a new trace filename and a build that supports tracing.

```text
python tools/perf13.py target/release/fastbridge.exe --folder "<photo-folder>" --pairing on --rounds 5 --visits 128 --trace visits.csv > rounds.csv
python tools/perf13_summary.py rounds.csv --trace visits.csv
```

The trace reports each visit in selection order without image names. Ready is the first receipt by the UI. Frame checkpoints are inside the app update and do not measure display scanout. Update gaps include any time between calls, including waiting for the worker and OS scheduling. Source is the delivered preview. The queued bytes and cumulative skipped writes are sampled at delivery and include speculative work, so skipped writes cannot be assigned to a specific photo from these counters alone. The summary cache counters include prefetches, whereas the trace counts only selected visits.

## Linked Develop detail

The two editors exchange the requested centre as a fraction of image width and height. Each canvas resolves it independently at the current display scale. If an axis fits entirely in a window, that window centres the image on that axis without feeding the clamped position back into the other editor. When linked, switching filmstrip photos carries the requested point forward. Fit resets the centre.

The Windows x64 native test used a disposable Nikon D40X NEF with a 3900 by 2613 developed image. The main and detached windows requested 566 by 528 and 758 by 676 detail textures respectively. Both were centred at (1560, 1568) for a requested point 40% across and 60% down. The test checked the resolved region and texture dimensions before saving. The two versions retained exposures of -1.0 and +0.75 EV. The working recipe table remained empty and the original file hash was unchanged. The process peaked at 867.59 MB during this two-editor session. This is separate from the 400 MB Browse target.

To reproduce, copy the public Nikon sample into a photos folder inside a fresh isolated profile. Set both GRAINSTRIDE_DATA_HOME and GRAINSTRIDE_CACHE_HOME to that profile, GRAINSTRIDE_SMALL_TEST=1 and GRAINSTRIDE_RAW_TEST=linked-detail. Run fastbridge --smoke with the photos folder. The test saves disposable versions inside the profile and reports LINKED_DETAIL with x, y, width, height and full image dimensions.

Additional egui tests simulate display scaling at 100%, 125%, 150% and 200%, a pointer drag on the second canvas, Fit, an aspect ratio change and focus reversal after clamping. Physical display transitions, monitor hot-plug and independent hardware colour profiles remain separate release checks.

### Compact laptop and saved-layout recovery

On Windows x64, `python tools/linked_detail.py <binary> --recover` verified
the two requested inner sizes with a detached editor returning from full
screen and minimization. A simulated 1366 by 768 laptop with a 708-pixel
work area and 16 by 40 points of window borders fits the 760 by 420 minimum
at 100%, 125% and 150%. Physical monitor changes still need testing.

For a native compact smoke run use `GRAINSTRIDE_SMALL_TEST=compact` with
`--smoke` and a temporary profile. The compact mode keeps the actual module
and menu rows. With five public RAWs the grid requested four tiles, so
the smoke harness explicitly requested the remaining tile before checking
the import window. `GRAINSTRIDE_RAW_TEST=full-brush` showed the photo,
brush controls and Done and Cancel at 760 by 420. With the filmstrip open,
the Scopes button beside Masking provides access to charts in short panels.
The same native window showed Source, Preview and Destination together with
five RAW samples, the thumbnail size control, two folders and the Workflow
dry run selector. This was a layout check with local copies. It did not
exercise a physical card or a camera disconnect.

## Develop to Workflow and Deliver

In an isolated profile, run the small-window test above with GRAINSTRIDE_RAW_TEST set to copy-workflow or copy-deliver. Use a fresh profile for each. Both routes save the Light version of a Nikon D40X NEF with +0.8 exposure and a horizontal crop. The first leaves the working edit empty and opens Flowchart with one named input. The second explicitly saves a pending -0.75 working edit and opens the Light version in Deliver. Check the original file hash before and after each run.

The native tests call the send action directly. A separate simulated pointer test checks the compact confirmation dialog, including cancellation, blocked actions and both save choices. The local proof test sends a cropped version with a radial adjustment through Workflow to a temporary proofing site. It checks the output dimensions, brightness difference and untouched source files. No images are uploaded. These tests do not establish parity with Adobe rendering or cover physical drive removal.

## Repeated RAW editing and module switches

On Windows x64 with DX12, run the following from the repository after building the release executable and preparing the five public samples. Omit `--raw` for the smaller reference PNGs.

```
python tools/mask_cycles.py target/release/fastbridge.exe --modules --undo --raw --cycles 50
```

The two profiles use copies of the Canon CR2, Nikon NEF, Olympus ORF, Pentax DNG and Sony ARW files. One starts without saved edits and the other with grouped luminance and colour masks. Each cycle changes three sliders, waits for a preview, restores the complete recipe through Undo and closes Develop. It then uses the normal module routing to open Deliver, wait for the photo preview, open Workflow on the same file and return to Browse. The harness checks the input hashes and counts each stage. It never runs the export. Times cover application frames and exclude physical display presentation. The first five Deliver visits use five different files. The next 45 revisit them in the same profile.

The initial diagnostic run overlapped local compilation. Median Deliver time across all 50 visits was 2,201 ms without edits and 2,268 ms with grouped masks. The median working set immediately after the final ten returns to Browse was 817 MB and 910 MB respectively. Use the measurements below to distinguish initial from repeat visits within the revised build. The two runs had different background load and cannot establish a controlled speedup.

| Revised build, 50 cycles each | No saved edits | Grouped masks |
| --- | ---: | ---: |
| Deliver first five, median ms | 1933.24 | 1931.73 |
| Deliver subsequent visits, median ms | 13.59 | 15.15 |
| Deliver all visits, p95 ms | 1933.24 | 1931.73 |
| Workflow median / p95 ms | 5.70 / 7.54 | 6.04 / 8.37 |
| Return to Browse median / p95 ms | 3.26 / 4.26 | 3.12 / 5.08 |
| Process peak MB including editing | 873.08 | 892.85 |
| Browse working set first / last ten returns, median MB | 601.96 / 647.51 | 620.67 / 612.97 |
| Browse after seven idle seconds MB | 523.53 | 508.97 |
| GPU allocations after seven idle seconds MB | 16.12 | 16.25 |

Both runs passed all 50 undo checks. The native test found zero remaining sensor textures after the idle period. The editing session still leaves Browse above the 400 MB target. This is a five-photo endurance test on one Windows machine, separate from a large-folder Browse benchmark. GPU allocation totals can overlap process memory.

Deliver's photo view and slideshow use a 1600-pixel RAW preview in the existing disk cache when enabled. Each lookup checks the saved version first. The cache key includes file identity and recipe and uses a separate revision from Browse, so an embedded or paired JPEG cannot substitute for the developed preview. Changes to the source or edits cause a fresh render. Exports always use the source. DX12 keeps a free sensor texture available for five seconds for rapid editing and releases it after inactivity.

## Graphics backends on Windows

Windows x64, Ryzen 5 PRO 5650GE with integrated Radeon graphics. Five alternating rounds of 128 visits per pass in the same folder of 465 paired items. Each round uses an isolated profile for each backend. Fresh means a new FastBridge cache. Reopened reuses that cache. The operating system file cache remains intact. These measurements used the same development binary with the backend forced through WGPU_BACKEND. They compare rendering backends, not application startup times.

| Backend | Cache | Visit p50 / p95 ms | Peak working set MB |
| --- | --- | ---: | ---: |
| DirectX 12 | Fresh | 57.12 / 155.13 | 303.48 |
| DirectX 12 | Reopened | 4.63 / 10.53 | 227.95 |
| Vulkan | Fresh | 89.90 / 133.40 | 344.68 |
| Vulkan | Reopened | 6.41 / 11.42 | 329.76 |

DirectX 12 had lower median latency and peak memory in both passes. Vulkan had lower p95 latency in the fresh pass. The table reports medians of pass percentiles and the highest process peak. Reproduce with a new trace filename and a folder containing at least 128 visible photos.

```text
python tools/perf13.py target/release/fastbridge.exe --compare-backends --folder <folder> --pairing on --rounds 5 --visits 128 --trace trace.csv > results.csv
python tools/perf13_summary.py results.csv --trace trace.csv
```

The Windows startup test forced first-adapter selection to fail using FASTBRIDGE_TEST_ADAPTER_FAILURE=1 in benchmark mode. The same process recovered, reported Vulkan and completed three visits. An explicit WGPU_BACKEND or WGPU_POWER_PREF takes precedence over the saved preference.

For an extended DX12 correctness check, add `--verify-gpu` to the four-module test. Each iteration compares two 1217-pixel previews against the CPU renderer using different input dimensions and the same reusable sensor surface. The 4 MiB limit applies separately to the compute output and readback buffers. Geometry uses the complete image dimensions across all strips. Exclude these verification runs from timing results. The 20-cycle check with and without saved masks compared 40 synthetic previews, with a maximum per-channel error of 21 out of 65,535 against a limit of 32. This checks FastBridge CPU and GPU consistency only.

### Return from Develop with one graphics backend

The next tests used the Windows default and the saved **Prefer Vulkan after restart** setting, with no WGPU overrides. Run `tools/mask_cycles.py` as described above, adding `--prefer-vulkan` for the second backend. Each row represents a separate 50-cycle process with the same five RAWs. Startup requests only the selected backend. The fallback runs only if initialization fails before the application opens. The revised path also shares a validated compute pipeline between editors on the same device, with separate tone tables and settings.

| Backend | Saved edits | Edit and undo median ms | Return to Browse median ms | Process peak MB | Browse immediately MB | Browse idle MB |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| DirectX 12 | None | 1474.37 | 3.10 | 850.79 | 612.30 | 464.08 |
| DirectX 12 | Grouped masks | 1587.95 | 3.20 | 822.30 | 562.01 | 474.18 |
| Vulkan | None | 1499.21 | 2.05 | 774.71 | 471.02 | 269.84 |
| Vulkan | Grouped masks | 1541.56 | 1.93 | 851.45 | 463.74 | 278.22 |

Immediate memory is the median of the final ten return samples. Idle memory is one sample seven seconds after the last cycle. Each run checked Undo, original hashes, and release of the final decoded image via a weak reference. DirectX reported zero idle sensor textures. The allocator report was unavailable on Vulkan. The default backend remained above 400 MB after heavy editing even though it met the browsing target in the folder test. Vulkan used less idle memory in this test but had higher median latency in the separate folder benchmark. These are device-specific observations.

### DirectX 12 memory after returning to Browse

The four-module command above now records the original seven-second sample and a second sample at fifteen seconds. Both use elapsed time from the final settled Browse frame. The module benchmark checks the release of the decoded source and counts sensor textures at seven seconds. No additional polling runs in normal use.

On Windows x64 with integrated Radeon graphics, each profile completed 50 RAW cycles, including Undo. All amounts are decimal MB. Peak covers the entire editing session. The last two columns report working set and private commit respectively.

| Saved edits | Median edit and undo ms | Median return ms | Peak MB | 7 s working / private MB | 15 s working / private MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| None | 1490.03 | 3.24 | 768.46 | 455.30 / 417.92 | 329.22 / 291.59 |
| Grouped masks | 1556.00 | 3.23 | 805.21 | 444.75 / 403.90 | 315.66 / 274.51 |

Both profiles exceeded the 400 MB browsing target at seven seconds and fell below it by fifteen seconds. The GPU allocator reported zero sensor textures at seven seconds. A separate six-cycle diagnostic observed a 120.25 MiB private region disappear between the eight- and ten-second samples. Its size matches the reusable sensor surface. The timing suggests delayed memory release on this machine. It does not establish which driver component held the memory or predict behaviour while actively browsing.

A trial with a 2.5-second texture reuse window measured 444.51 and 562.68 MB at seven seconds, with median edit and undo times of 1550.98 and 1662.96 ms. That change was discarded. FastBridge retains the five-second reuse window. Repeat on other hardware before closing the memory checkpoint.

### Active Browse after editing

Run the following command to start selecting photos on the first settled Browse frame after the final module cycle. The test visits the same five RAWs in order 160 times in total, requesting a selection every 100 ms or after the last preview completes, whichever comes later. It checks the selection order. Timing ends at the second ready application frame and excludes pacing and physical display presentation. The usual idle checks start **after** the active sequence.

```
python tools/mask_cycles.py target/release/fastbridge.exe --modules --undo --raw --cycles 50 --follow-browse
```

On Windows x64 with integrated Radeon graphics and DX12, one short run per configuration used ten cycles before the 160 visits. The original memory throttle stopped all ordinary Browse lookahead. The revision allows a single directional lookup of an existing RAM or disk preview at up to 1024 pixels while throttled. Misses cannot initiate a speculative source decode. The preview cache limit remains unchanged.

| Saved edits | First 40 median ms before / after | All 160 median ms before / after | Active peak MB before / after |
| --- | ---: | ---: | ---: |
| None | 9.02 / 5.47 | 8.53 / 5.31 | 539 / 664 |
| Grouped masks | 9.11 / 5.72 | 8.63 / 5.48 | 540 / 623 |

Those short runs had higher peak memory in the revised build. The first active samples already showed 660 MB and 619 MB, so the change in peak cannot be attributed to the lookahead alone. The following longer runs used the revised build and 50 cycles each. Working sets are decimal MB at the first preview, first preview at or after 7 and 15 seconds, and maximum sampled during the sequence.

| Saved edits | Median / p95 / max ms | First MB | 7 s MB | 15 s MB | Active peak MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| None | 5.34 / 7.16 / 10.02 | 477 | 453 | 320 | 481 |
| Grouped masks | 5.31 / 6.67 / 9.27 | 541 | 486 | 341 | 545 |

All 320 previews finished in under 11 ms. The 400 MB target was met by 15 seconds in these runs, with an overshoot at seven seconds. These results cover a small warm working set on one PC. They do not measure uncached folder performance or establish results on other GPUs.

A separate traced Browse run used 465 paired items and five rounds of 128 visits per pass. Fresh-cache median and p95 visit times were 64.32 and 180.49 ms with a 333.16 MB peak. Reopening the cache measured 4.90 and 10.39 ms with a 294.90 MB peak. No cached visit exceeded 50 ms in 640 visits. This separate check started a new process for each pass.

## Pinned Develop filmstrip

Use an isolated profile and cache, set `GRAINSTRIDE_DESK_TEST=pinned-strip` and run the Windows release binary with `--smoke` on a folder of at least five disposable photos. Keep the first three files readable and distinct. The smoke check detaches Develop and turns off Follow Browse. It sets exposure to +0.875 EV, substitutes a different visible Browse list for the keyboard input passes and sends Page Down and Page Up through the detached filmstrip. It verifies the other photo, the saved in-memory draft, the restored exposure and the unchanged Browse selection.

The Windows x64 run used 17 mixed entries and stepped from Nikon D40X NEF to Olympus E-P3 ORF and back. The process peaked at 658.78 MB across Browse and Develop, including RAW decoding. The process exited successfully and all 17 input hashes matched. The test uses simulated key events and focus on a real detached window. Physical keyboards, display removal, independent DPI changes and navigating a different drive still need hands-on verification.

An earlier five-round trace of the 519d923 production code used the same 465 grouped photos as the previous browsing study, with 128 visits per pass. The median of visit medians was 63.86 ms fresh and 4.97 ms reopened. Maximum working sets were 330.35 and 297.40 MB respectively. All 640 reopened visits read the disk cache and took less than 50 ms. The occasional delays in the previous alternating comparison did not recur, leaving their cause unresolved.

## Installed Linux application checks

The Ubuntu x64 and ARM64 package jobs launch the installed application through `/usr/bin/fastbridge` on a private X11 display with Vulkan. They exercise linked detail and proof handoff in separate disposable profiles. These checks cover native windows on one virtual display. They cannot verify physical monitor placement, mixed DPI or GPU performance.

Run `python tools/linked_detail.py target/release/fastbridge.exe` on Windows with the public Nikon D40X sample installed. The native test checks that two Develop windows share one decoded original, focus within one pixel of the same off-centre target, and save Light at +0.75 EV and Dark at −1 EV without changing the master recipe. The script checks the completion event, both regions and the RAW hash.

The Windows x64 run on a 3900 × 2613 image returned 566 × 528 and 758 × 676 regions. Both centred on (1560, 1568).

On a desktop with a window manager, add `--recover` to exercise **Bring windows here** twice while both edits are pending. The app enters full screen in the detached editor, restores it, minimizes it, and restores it again. It checks the reported window state, scheduled resize and visible origin before continuing the linked detail and save checks. The test invokes the same action as the menu directly. The test then recalls a saved layout while the detached editor is full screen and again while minimized. It waits for the actual client area to reach 800 by 440 and 880 by 550 points respectively. Both edits stay open for the linked zoom, save and master-file checks. The Ubuntu package jobs keep the unmanaged Xvfb check and run `bash linux/window-recovery.sh /usr/bin/fastbridge` separately. That script starts Openbox on a private 1366 x 768 X11 display, waits for the window manager to claim it, then exercises both recovery paths with the installed application.

On Windows x64 four consecutive standalone runs completed both recoveries and returned the same two regions. One earlier attempt during a concurrent test build reached the 60-second timeout before requesting full screen. Two GPU preview timings were about 60 seconds. The cause remains unresolved. The unplug and taskbar cases at 150% use simulated viewport inputs. Physical disconnection still needs a multi-display test.

## Concurrent Develop GPU previews

Use `python tools/linked_detail.py target/release/fastbridge.exe --stress 192` on a GPU desktop. Both windows edit disposable versions of the same Nikon RAW. Each pair alternates opposing exposure values, waits for both full preview recipes to settle, and records the elapsed time including application frames. The test requires GPU previews, checks linked detail after the last edit and verifies both saved versions and the unchanged original. The 60-second application deadline includes launch, so reduce the pair count on slower machines.

The original Windows x64 DX12 run sometimes stalled for about 60 seconds before the first pair completed, even without a concurrent build. The pinned wgpu-hal DX12 implementation uses one auto-reset event per device for blocking waits. Concurrent waits could miss a wake-up. FastBridge now allows one blocking wait at a time on Windows while keeping submissions and CPU work concurrent. This addresses a plausible cause. The precise stalled call was not captured.

On AMD Radeon integrated graphics, five alternating runs per build compared whole texture replacement with in-place updates when the dimensions match. Both builds used the wait fix. All 1,920 pairs completed. Values are medians of the five runs except for the two worst-case columns.

| Texture update | Pair median ms | Pair p95 ms | Slowest pair ms | Median peak MB | Highest peak MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Replace | 37.04 | 40.32 | 55.83 | 1233.0 | 1234.5 |
| Reuse | 34.96 | 37.96 | 47.72 | 1001.2 | 1226.6 |

A separate `--recover --stress 64` run during the fixture tests completed all 64 pairs (median 40.06 ms, maximum 53.01 ms), restored the detached window from both full screen and minimized states and verified both versions. This adds concurrent CPU load. It does not recreate the exact scheduling of the original timeout.

The first 565 rows of the two 960 × 600 foreground mask captures matched exactly, including the photo, mask, guides and histogram. The excluded footer shows timing. The 400 MB target applies to ordinary Browse.

Two five-round comparisons reversed the starting build on the 465-item paired folder. The original build used neither fix. Fresh median results varied with run order (34.26 vs 49.60 ms, then 42.38 vs 36.68 ms, original first in both comparisons). Pooling 1,280 visits per cache state per build gives the following. Both executables were named `fastbridge.exe`.

| Browse | Mean ms | Median ms | p95 ms | Over 50 ms | Peak MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Original fresh | 65.10 | 38.30 | 180.89 | 572 | 335.76 |
| Updated fresh | 63.39 | 39.31 | 179.89 | 582 | 337.69 |
| Original reopened | 6.13 | 4.77 | 10.41 | 0 | 294.54 |
| Updated reopened | 5.81 | 4.58 | 10.35 | 0 | 298.25 |

## Develop filmstrip return

Run `python tools/done_strip.py target/release/fastbridge.exe` from the repository root. The Windows x64 check at 960 × 600 selected the last and first of 24 generated charts, adjusted the first to −0.5 EV, sent Page Down through the filmstrip, adjusted the last to +0.75 EV and requested Done. The native run verified the two recipes, an unchanged intervening recipe, both selected paths, the range anchor, the immediate adjusted preview and the fully visible active tile after scrolling. The script checked all 24 original hashes. The Ubuntu package jobs run this check with the installed launcher.

A separate Windows x64 run with a disposable Nikon D40X NEF returned the adjusted preview in 19.37 ms and read it again from RAM in 0.3 ms. This single handoff measurement starts after saving and excludes display presentation and time spent waiting for any pending edit.

## Native proof handoff

From the repository root with a release build, use a fresh directory for each run.

```
python tools/proof_smoke.py target/release/fastbridge.exe target/proof-check-01
python tools/proof_smoke.py target/release/fastbridge.exe target/proof-check-02 --publish
python tools/proof_smoke.py target/release/fastbridge.exe target/proof-check-03 --publish --large
```

The Windows x64 DX12 run at 960 × 600 used two generated PNG charts, a 640 × 360 landscape and a 320 × 480 portrait. Scripted actions inside the native app save a named landscape edit with exposure, crop and a local radial adjustment. Workflow adds the portrait, runs a local proof dry run and sends the checked sources to Deliver. The captured review showed two new photos, four JPEG derivatives and a new index. The default run stops before publication. It verifies both original hashes, an empty destination and the three handoff events. Inspect the new profile's `target/editor.png` for the folder name, the Light version, the unversioned portrait and both actions.

With `--publish`, the native test calls the local installer on the reviewed assets after capturing the window and checking the destination is empty. It checks the index links, JPEG hashes, dimensions and green-channel centre intensity relative to the sides at mid-height. The green ramp varies vertically, so the radial adjustment should brighten the centre of the virtual copy alone. This is a scripted handoff and does not simulate clicking Publish.

On Windows x64, the cropped preview measured 384 × 360 with a centre lift of 90 levels. The original portrait measured 320 × 480 with a difference of −1. Avoiding thumbnail enlargement reduced the two thumbnails together from 38,668 to 18,811 bytes on these generated charts. Only the ICC creation timestamp differed between the full previews before and after the change. The doubled charts produced 560 × 525 and 373 × 560 thumbnails, with centre differences of 87 and 1. All three runs preserved both source hashes. Existing published assets remain eligible for reuse.

The release tests exercise publishing separately in temporary local directories. They interrupt the second staged JPEG, check the unchanged previous site, replace a newly installed preview with an identical independent copy before rollback, and retry. A folder substitution test swaps the destination after the replacement page has flushed. Both folders retain their original index and the substitute folder retains its independent temporary file. The interruption checks also ran on a physical USB exFAT drive. On Windows this exposed a changed file ID after moving the staged JPEG. Tracking the handle across the move restored rollback without adopting a replacement file.

The `recover_saved_proof_after_process_exit_before_index` test exits a child process after installing both changed JPEGs and before replacing the page. It bypasses destructors. On Windows NTFS and USB exFAT the parent verified the previous page and all previous assets, loaded the saved project, retried the update and reopened it with both photos reusable. A separate Windows check moved a file across the legacy 260-character path limit and rejected a second move over the same name. The USB run included 12 checks covering import, file replacement, long paths, profile persistence, JPEG publication and web proofs. It did not interrupt power, physically disconnect a drive or terminate the process during a filesystem write. If a folder disappears during publication, FastBridge leaves files it can no longer identify alone.

The native proof test with `--publish` also ran under a 225-character Windows profile directory. Before the profile fix, Develop failed to open and the 253-character database path held a zero-byte file. Using the SQLite Windows long-path driver with an extended path allowed the same workflow to create the database and verify both originals and all four JPEGs at path lengths of 263 and 264 characters. This test exercises the application profile and web publication. It does not establish support for every external codec or network share.

### Reuse after editing under memory pressure

The follow-browse test also reports the first sample after the last excursion above 400 decimal MB. It requires at least one further second at or below target through the end of navigation. It reports an unconfirmed recovery if the observation ends too early. The two latency groups are descriptive. Cache state, selection order and time since editing can all affect these samples.

On Windows x64 with DirectX 12, each row covers 50 RAW cycles with Undo followed by 160 selections. Times cover application frames. Memory is process working set in decimal MB. The peak includes editing.

| Reuse policy | Masks | Edit median ms | Preview median / p95 ms | Peak MB | Active Browse at 7 / 15 seconds MB |
| --- | --- | ---: | ---: | ---: | ---: |
| Five seconds | None | 1493 | 5.34 / 7.14 | 682 | 386 / 254 |
| Five seconds | Grouped | 1576 | 5.33 / 6.83 | 736 | 405 / 271 |
| 800 ms in pressured Browse | None | 1609 | 7.56 / 32.62 | 806 | 370 / 336 |
| 800 ms in pressured Browse | Grouped | 1594 | 5.48 / 7.14 | 924 | 568 / 567 |
| Two selection changes in pressured Browse | None | 1482 | 5.27 / 6.48 | 880 | 365 / 321 |
| Two selection changes in pressured Browse | Grouped | 1601 | 5.24 / 6.96 | 809 | 361 / 350 |

Keep the five-second reuse window. Neither experiment demonstrated a consistent speed benefit or lower retained memory. The selection rule improved both seven-second readings in this run, but both fifteen-second readings were higher. Each combination ran once on the same machine. Timing and allocation variance preclude attributing peak differences to the policies alone.

### Sharpened web JPEG exports

Run `python tools/web_batch.py <release-test-executable>` from a checkout with the five public samples. Use the test executable from `cargo test --release --locked --no-run` and make the normal decoder libraries available. Each round runs two fresh processes, alternating order. Serial calls the single-photo export path in sequence. Scheduled uses the regular batch worker, including progress and completion. The temporary destination starts empty for each process.

Windows x64, 12 logical processors, five rounds of Canon CR2, Nikon NEF, Olympus ORF, Pentax DNG and Sony ARW. JPEG quality 90, 2,048 pixel long edge, sRGB, Screen sharpening at Standard strength. Time spans the five exports, excluding process startup. Peak is the test process working set in decimal MB. No browser was active inside that process.

| Method | Five batch times in seconds | Median seconds | Photos/s | Maximum peak MB |
| --- | --- | ---: | ---: | ---: |
| Serial | 8.456, 8.884, 8.280, 8.298, 8.286 | 8.298 | 0.603 | 247.40 |
| Scheduled, three workers | 4.226, 4.077, 4.103, 4.095, 4.080 | 4.095 | 1.221 | 413.49 |

The script verified all input hashes and compared filenames and JPEG contents across the ten processes. The only omitted bytes are the validated 12-byte creation date in the generated ICC header, which changes even between serial runs. Image data, colour tags and other metadata matched. This measures a small derivative batch. Full-size sharpened JPEGs still run serially. Concurrent browsing latency and sustained use on larger shoots require separate measurements.

A separate Windows test ran the native browser against 2,048 temporary paths backed by those five public samples. After one priming pass, each condition ran three times with 128 cached visits per run, rotating the order. The browser started 350 ms after the export process launched. In each overlap trial the export process was still running when Browse finished. Values below are medians across the three runs, except peak memory.

| Separate export process | Median visit ms | p95 visit ms | Browser peak MB | Batch seconds |
| --- | ---: | ---: | ---: | ---: |
| None | 5.17 | 9.43 | 282.06 | — |
| Serial | 5.51 | 9.55 | 282.91 | 8.57 |
| Scheduled | 5.85 | 10.33 | 296.84 | 4.23 |

Scheduled export increased median visit time by 0.34 ms and p95 by 0.79 ms versus serial export. Both exceed the 5% investigation threshold. Confirm with five alternating runs in a shared app process before deciding whether to reduce concurrency during active navigation. These measurements exclude the physical display and do not test contention for shared app resources.

### Same-process Browse and web export

Run `python tools/web_browse.py target/release/fastbridge.exe` on a desktop with the five public samples. The script primes 128 visits across 2,048 temporary paths, then rotates the order of Browse alone, serial export and scheduled export for five rounds. Each trial starts a fresh app process with the same temporary profile. The export worker starts just before the first timed selection. The benchmark fails if the worker has finished by the last visit, any visit requires rendering, the RAW input hashes change or any JPEG differs except for the validated profile timestamp. Reduce `--visits` on systems where export finishes too soon.

The test uses the app's batch worker with the same five 2,048-pixel Screen-sharpened JPEGs as above. It skips interactive queue setup. Time includes polling for worker completion after navigation. Each trial measures visits through the second application frame, excluding physical presentation. Runs used Windows x64, DirectX 12 and 12 logical processors. Each build ran its own five-round block. The numbers are medians across the rounds, including the median of the process peaks. Memory includes export buffers.

| Build and activity | Median visit ms | p95 visit ms | Export seconds | Peak MB |
| --- | ---: | ---: | ---: | ---: |
| Original waits, Browse only | 5.06 | 8.68 | — | 281 |
| Original waits, serial | 5.47 | 9.32 | 10.82 | 464 |
| Original waits, scheduled | 9.07 | 14.18 | 4.54 | 634 |
| Adjusted waits, Browse only | 5.17 | 8.57 | — | 281 |
| Adjusted waits, serial | 5.54 | 9.23 | 10.97 | 461 |
| Adjusted waits, scheduled | 6.50 | 12.20 | 4.68 | 635 |

Temporary CPU buffers can trigger the DirectX 12 wait for every grid frame. While at least two images are processing, Browse keeps the smaller preview cache and restricted lookahead but skips that wait below 700 MB. Full-screen, comparison and the editor retain their existing waits. The 700 MB threshold controls GPU synchronisation only. It is neither an allocation limit nor a new normal browsing target.

This cut median visit time during scheduled export by 28% and p95 by 14%. Median batch time increased by 3%. The highest measured peak was 662 MB in the adjusted scheduled trial. Concurrent browsing still trails browsing alone. Repeat on other graphics hardware and larger mixed folders.

### Windows preview read overlap

Use the same executable name in separate folders for A/B tests. On this Windows x64 Radeon system, byte-identical copies with different names reported roughly 114 MB versus 182 MB at the start of cached trials. Both selected DirectX 12. A second folder containing the original executable name reproduced the larger working set. Changing window size and disabling the optional GPU preview compute path did not explain the gap. These measurements do not identify the allocating component. The earlier comparison with mismatched executable names cannot isolate code changes.

With both executables named `fastbridge.exe`, compare 9233be1 against the higher Windows threshold for a second preview read. Use `tools/perf13.py` with `--visits 128 --rounds 5 --trace <new-file>`. Use `--folder <path> --pairing on` for the real-folder test. The mixed fixture repeats five public RAWs across 2,048 paths. Fresh runs start with a new app profile and leave the OS file cache intact. Reopened runs reuse the profile. Both use a new process. Timings are medians across five alternating rounds through the second application frame. Peaks are maxima in decimal MB.

| Folder and cache | Median ms before / after | p95 ms before / after | Peak MB before / after |
| --- | ---: | ---: | ---: |
| 465 items, fresh | 65.03 / 44.33 | 185.57 / 180.94 | 329.65 / 334.22 |
| 465 items, reopened | 5.01 / 4.51 | 10.35 / 10.18 | 294.72 / 294.72 |
| Mixed fixture, fresh | 21.24 / 15.67 | 43.22 / 35.52 | 322.87 / 323.53 |
| Mixed fixture, reopened | 4.91 / 4.92 | 8.87 / 8.43 | 281.58 / 281.71 |

Fresh median latency fell in every paired round for both folders. In the real folder, uncached visits over 50 ms fell from 367 to 292 out of 640. The slowest uncached visit still took 213 ms. All 640 reopened visits on the updated build completed within 14 ms. Reopened performance varied by workload. The change permits overlapping a second read below 315 MB rather than 280 MB, only for eligible unedited JPEG or RAW previews up to 1,024 pixels on Windows. The existing slow-read checks, two-job bound, pressure mode and 320 MB cache trim point still apply.


## Browse preview colour and frame timing

Run `python tools/rendered.py target/release/fastbridge.exe` after verifying the five CC0 samples. The test opens a disposable folder with 33 names cycling through five captures. Each of five rounds starts with an empty application cache and then reopens it. After checking the initial frame the test injects 32 Right Arrow events through egui. For every visit it checks selection order, a change from the previous frame and 576 sampled pixels against the colour-mapped preview. It checks the hashes of all five sources after the runs. The test only requests screenshots when both benchmark and frame checking are enabled.

The previous DX12 GPU preview encoded sRGB twice. The first Sony image gave a mean absolute difference of 52.56 per channel on a 0–255 scale. The CPU reference passed. A check of exposure computation alone missed the problem because it occurred later, when the UI sampled the texture. Browse now uses a sampled sRGB texture, skips exposure processing at zero EV and allocates an adjustment buffer on demand. The startup check includes row padding, alpha and a return to zero EV.

Readback measures the interval from synthetic input through delivery of the GPU screenshot event. It includes a frame copy and excludes hardware input and physical display latency. The reference samples nearest pixels while the UI interpolates, so small differences are expected. This test detects gross colour shifts and stale frames. It does not establish camera profile accuracy or monitor calibration.

On Windows x64 DX12, the corrected build returned 160 fresh and 160 reopened frames. Median / p95 readback was 17.75 / 38.03 ms fresh and 11.08 / 12.73 ms reopened. Maximum working sets were 315.12 and 301.36 MB respectively. Mean channel differences ranged from 1.27 to 3.41, matching the range in the five-visit CPU reference. Small-window DX12 and Vulkan checks each passed five visits per cache state with differences from 1.34 to 4.77. All checks used synthetic input.

Separate ordinary Browse runs compared the previous renderer with the correction on a real folder of 465 items with pairing enabled. Both binaries contained the diagnostic, disabled here. Five alternating rounds of 128 visits per cache state and build used the standard two-frame visit metric. Values are medians across rounds and maximum process working sets.

| Renderer | Cache | Visit median ms | Visit p95 ms | Peak MB |
| --- | --- | ---: | ---: | ---: |
| Previous | Fresh | 45.32 | 174.27 | 336.81 |
| Corrected | Fresh | 41.07 | 187.38 | 335.16 |
| Previous | Reopened | 4.41 | 9.95 | 294.80 |
| Corrected | Reopened | 5.02 | 10.35 | 290.46 |

Earlier trials with separate submissions and then a combined upload and display copy showed reopened median penalties of 0.86 and 0.91 ms respectively. Writing whole RGBA words with the combined submission reduced the observed gap to 0.61 ms. Fresh p95 varied across trials. Keep the corrected colours and investigate cached presentation overhead and slow fresh visits on additional hardware.

### Memory at verified Browse frames

Run `python tools/rendered.py <binary> --memory --rounds 5 --visits 64`.
Windows x64, GPU previews, five public RAWs repeated over 65 paths. Each
round used a new profile and then reopened that profile. The OS file cache
was uncontrolled. Each row pools 320 visits. Timings are synthetic Right
Arrow through screenshot delivery, including readback. The allocator query
runs between visits and may change prefetch timing.

| Profile | Median / p95 ms | Over 33 ms | Peak working set MB | Max private MB | Max GPU allocated / reserved MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Fresh | 17.27 / 38.95 | 38 | 314.62 | 282.75 | 28.84 / 37.75 |
| Reopened | 11.17 / 15.09 | 0 | 286.60 | 250.71 | 17.24 / 29.36 |

All 640 requested frames arrived in order. The largest mean absolute
channel error was 3.41 on an 8-bit scale. Physical display latency and
dropped refreshes remain unmeasured. Peak working set uses the process
high-water mark. Private and GPU maxima are sampled at readback. The wgpu
allocator report covers its own allocations and reservations only. Do not
sum those columns or treat them as total VRAM. Linux reports anonymous RSS
in place of Windows private bytes. Missing GPU reports fail the memory run.

All 38 fresh visits over 33 ms were at the Canon EOS 350D slot. A follow-up
used eight new profiles with 60 visits each. For photo number i starting
at zero, use sample index (i * step) modulo five in samples.csv order.
Steps were 1, 2, 3, 4, 4, 3, 2, 1. This changes every predecessor twice.
The CR2 accounted for 57 of the 58 visits over 33 ms. Its per-run median
ranged from 29.8 to 37.0 ms. LibRaw returned a 3,343,866-byte 3456 by 2304
JPEG for that file, compared with 819,172 to 1,253,503 bytes for the other
four. Profile extraction, JPEG decoding and resizing separately before
attributing the delay to any one stage. One file cannot establish general
performance for that camera or format.

### Where fresh RAW preview time goes on Windows

Run `cargo test --release --locked preview_stage_timings -- --ignored --nocapture`
with the public fixtures installed. On Windows x64, each sample had one
warmup and eleven measured passes. All twelve Browse outputs for each file
matched pixel for pixel. Values below are medians in milliseconds.

| Sample | LibRaw extraction | Native JPEG | WIC scaled JPEG | Browse decode |
| --- | ---: | ---: | ---: | ---: |
| Canon EOS 350D | 3.42 | 31.14 | 35.56 | 38.48 |
| Nikon D40X | 0.93 | 16.01 | 21.03 | 22.21 |
| Olympus E-P3 | 1.16 | 16.57 | 21.19 | 22.82 |
| Pentax K-7 | 1.15 | 20.40 | 22.93 | 24.43 |
| Sony ILCE-7SM2 | 1.07 | 10.42 | 14.54 | 15.74 |

These measurements overlap. Extraction includes a test-only copy of the
compressed JPEG. Native JPEG asks Windows for the nearest supported BGR
size, 1728 by 1152 for the Canon. The scaled path decodes the same bytes,
resizes to a 1024-pixel long edge and converts to RGBA. Browse decode
runs the complete file-to-preview decoder independently, excluding cache
writes, prefetch, tile generation and display. The native pass alone
accounts for most of the time on this CR2. A subtraction would mix resize,
format conversion and decoder differences.

A scheduling trial started the second eligible preview in the same layout
pass as the first. Five alternating rounds of 64 visits per build and cache
state with `tools/rendered.py --memory` showed fresh median readback moving
from 18.14 to 17.34 ms, p95 from 38.70 to 38.83 ms and the Canon median
from 33.50 to 35.97 ms. Fresh visits over 33 ms rose from 35 to 47 of 320.
Reopened median moved from 11.03 to 11.27 ms. Keep existing scheduling.

### Parallel JPEG restart intervals on Windows

For 1024-pixel previews on Windows with at least six logical CPUs, split
eligible single-scan 4:2:2 JPEGs at the midpoint restart marker. The two
WIC decoders write to disjoint slices of one output. Only one helper can
run across the process. The original path handles other inputs, a busy
helper, or a failed band decode. This leaves export, full resolution and
Linux unchanged. The Canon, Nikon and Sony samples have no restart markers.

Run `cargo test --release --locked compare_bands -- --ignored --nocapture`.
Over twelve alternating passes per file every output byte matched the
single decoder. After warmup, median decode and resize on this x64 PC
went from 21.55 to 17.25 ms for Olympus E-P3 and 24.24 to 18.19 ms for
Pentax K-7. The synthetic parser test covers escaped bytes, truncation,
wrong sampling, misaligned intervals and broken restart sequences.

Use `python tools/rendered.py <before> --compare <after> --memory --rounds 5 --visits 64 --restart-pair`
for the two eligible fixtures. Omit `--restart-pair` and use 128 visits for
the longer five-camera check. Compare with the pre-change Windows build
from the memory-report experiment. Each row pools five alternating rounds.
Times span synthetic input through screenshot delivery. Memory is the
maximum reported process working set in decimal MB.

| Set | Median ms before / after | p95 ms before / after | Peak MB before / after |
| --- | ---: | ---: | ---: |
| Two eligible, fresh | 18.23 / 18.31 | 26.56 / 24.19 | 317.74 / 315.07 |
| Two eligible, reopened | 11.80 / 11.28 | 15.33 / 15.59 | 301.36 / 286.23 |
| Five, fresh | 18.72 / 17.06 | 43.09 / 38.02 | 424.13 / 325.19 |
| Five, reopened | 10.99 / 10.67 | 14.23 / 13.14 | 289.60 / 289.48 |

The longer mixed run improved fresh median and p95 in each round. Visits
above 33 ms still rose from 106 to 109 of 640. In two additional 64-visit
mixed trials, reversing initial build order, fresh p95 moved from 39.47 to
38.66 and from 40.24 to 40.35 ms. In the latter trial the revised build
reached 566.87 MB at the final fresh visit of round one, including 538.49 MB
private bytes, while wgpu reported 28.51 MB allocated. The spike did not
repeat in the longer run. Keep intermittent memory growth open. All
6,400 checked frames across these four comparisons agreed on the reported
image error and change metrics between builds. Cached visits bypass JPEG
decoding, so differences there are a control for run variability.

### Sustained keyboard browsing with and without screen capture

Windows x64, DX12. Use
`python tools/rendered.py <binary> --memory --compare-capture --rounds 3 --visits 512`.
The two modes inject the same Right Arrow events after the previous sample,
verify the selected index and wait for its preview to reach layout. Each
uses an independent profile, reopened on a second launch. The first mode
alternates by round. All runs used the five public RAWs repeated over 513
paths with the OS file cache uncontrolled.

* **Arrow** samples the next input pass after drawing the preview. It
  leaves the pixel columns blank. This mode checks navigation and memory
  without a screenshot. It cannot verify display presentation.
* **Readback** waits for screenshot delivery and checks the selected
  preview against the framebuffer. This adds GPU copies and CPU work,
  changing the interval between selections. Both modes collect the wgpu
  allocator report outside the timed interval.

| Route | Peak MB by round | Final MB by round | Median sample ms by round |
| --- | --- | --- | --- |
| Arrow fresh | 319, 323, 314 | 307, 309, 304 | 5.76, 6.07, 5.60 |
| Arrow reopened | 265, 261, 260 | 260, 255, 255 | 3.56, 3.78, 3.95 |
| Readback fresh | 801, 325, 324 | 358, 286, 282 | 19.66, 17.18, 16.59 |
| Readback reopened | 302, 296, 291 | 296, 292, 287 | 10.96, 11.92, 10.59 |

All 3,072 arrow-only selections stayed below the 400 MB soft target.
All 3,072 readbacks passed the image checks. The first fresh readback run
had 86 samples at or above 400 MB while wgpu reported at most 41 MB in
allocations. In a separate three-round check of the previous build with
the same files, direct selection without readback peaked at 324 MB and
one fresh readback run reached 531 MB before returning to 295 MB. These
observations isolate a workload that reproduces the spike. They do not
identify the allocator or exclude high memory use during other workflows.
Retain the readback stress test and report its peaks separately from the
keyboard control. Neither sample time measures physical display latency.

### Rust heap during sustained keyboard browsing

Use a separate diagnostic build. The optional allocator counts requested
bytes across Rust threads. Its atomics change timing, so use the default
build for speed comparisons. Normal builds omit the allocator and counters.

```text
cargo build --release --locked --features bench-heap --target-dir target/heap
python tools/rendered.py target/heap/release/fastbridge.exe --heap --memory --compare-capture --rounds 3 --visits 512
```

Windows x64 DX12, five public RAWs repeated as above. Each row covers
1,536 visits across three launches. Windows peak is the highest process
working set reported through the last sample. Rust peak tracks outstanding
allocation requests including between samples. Device allocations are
sampled after each visit. All sizes use decimal MB. These numbers measure
different things and must not be added together.

| Route | Windows peak MB | Rust peak MB | Max wgpu allocations MB | Samples at least 400 MB |
| --- | ---: | ---: | ---: | ---: |
| Arrow fresh | 324.29 | 84.15 | 34.54 | 0 |
| Arrow reopened | 260.10 | 77.95 | 11.01 | 0 |
| Readback fresh | 484.50 | 85.79 | 40.89 | 127 |
| Readback reopened | 297.22 | 79.42 | 17.56 | 0 |

All 127 elevated samples came from the third fresh readback run. Their
median live Rust heap was 19.77 MB, down from 50.64 MB across the other
fresh readback samples. Both groups had median wgpu allocations of 39.65 MB.
Median sample time rose from 17.56 to 41.82 ms. Browse trims its preview
cache above 320 MB and starts throttling at 380 MB, so timing during a
spike includes the response to pressure.

A second check used `--rounds 1 --visits 2048` with the same options.
All 4,096 screenshots passed the pixel checks. Peak working sets were
325.11 MB fresh and 305.21 MB reopened during readback, and 324.53 MB
fresh and 272.04 MB reopened with keyboard input alone. The maximum Rust
peak across these four launches was 85.84 MB. The longer check did not
reproduce the intermittent increase.

Live Rust allocations cannot account for most of the 485 MB run's increase. The
counters exclude retained free heap blocks, native libraries and driver
allocations outside Rust. The cause of the earlier 801 MB peak remains
unverified. Do not reduce the normal browsing cache on this evidence alone.

### Windows heap and graphics memory during Browse

Use a Windows diagnostic build with the same five public RAWs. The optional
`--native` flag includes the Rust and wgpu counters. Each launch checks
every visit and must exit successfully. Keep the executable and DLLs together.

```text
cargo build --release --locked --features bench-heap --target-dir target/heap
python tools/rendered.py target/heap/release/fastbridge.exe --native --compare-capture --rounds 3 --visits 512
```

On Windows x64 DX12, each row covers 1,536 visits over three launches.
The Windows peak includes time between samples. Other memory columns are
the maximum sampled values in decimal MB. HeapSummary covers the default
process heap. DXGI reports process usage summed across hardware adapters
on node zero. Non-local usage was zero throughout. These counters overlap.
Do not add them. Sampling occurs outside the timed interval but can affect
subsequent work. Use ordinary builds for published speed measurements.

| Route | Windows peak MB | Default heap committed MB | DXGI local MB | Samples at least 400 MB |
| --- | ---: | ---: | ---: | ---: |
| Arrow fresh | 322.46 | 121.57 | 81.26 | 0 |
| Arrow reopened | 260.51 | 95.51 | 45.47 | 0 |
| Readback fresh | 701.38 | 121.34 | 87.55 | 139 |
| Readback reopened | 296.39 | 108.10 | 60.02 | 0 |

All 139 elevated samples occurred in the third fresh readback launch.
Visit 169 had the largest sampled working set at 695.26 MB. Private
commit was 660.50 MB, default heap commitment 57.55 MB, live Rust requests
20.22 MB, wgpu allocations 39.65 MB and DXGI local usage 85.19 MB.
Private commit fell to 242.35 MB by visit 289. The other fresh readback
launches peaked at 325.19 and 326.14 MB. Median sample time was 40.54 ms
during the elevated samples and 16.57 ms for the other fresh readbacks.

The extra private commitment is not explained by retained blocks on the
default heap or a matching increase in DXGI usage. Other heaps, direct
virtual allocations and CPU-side driver storage remain possible. Trace the
size and lifetime of private regions around the next increase before
changing the preview cache. This does not establish a driver leak.

## Direct Browse uploads

Neutral exposure now copies the reusable upload buffer straight to the sampled sRGB texture. The first nonzero exposure allocates compute buffers on demand and copies the original into the shader input. Subsequent exposure changes reuse it. Selecting another photo invalidates the input. The startup comparison resets exposure without a reload, then switches to a horizontally flipped ramp to catch stale pixels.

Two five-round Windows x64 DX12 comparisons started in opposite orders, alternating every round. The reference was 68992d5. The second direct build also used a nonblocking check for the mapping callback after the GPU wait and strengthened the startup comparison. Each row pools 1,280 individual visits from the same 465-item paired folder. Peak MB is the maximum process working set across both comparisons. Total is the sum of visit times, excluding startup and scans.

| Path | Cache | Median ms | p95 ms | Total seconds | Peak MB |
| --- | --- | ---: | ---: | ---: | ---: |
| Intermediate buffer | Fresh | 47.27 | 175.13 | 83.47 | 336.36 |
| Direct | Fresh | 49.26 | 172.35 | 80.49 | 335.41 |
| Intermediate buffer | Reopened | 4.80 | 10.41 | 7.85 | 293.44 |
| Direct | Reopened | 4.52 | 10.48 | 7.90 | 283.74 |

Reopened median improved in both comparisons. Reopened p95 and total were slightly higher. Fresh median changed direction between comparisons. The median time between preview readiness and the second frame moved from 5.02 to 4.99 ms fresh and 3.18 to 3.10 ms reopened. Treat the fresh-cache results cautiously because decode and storage latency dominate these visits.

The final build passed 320 DX12 screenshot visits with the five public RAWs. Reopened median / p95 readback was 11.01 / 13.18 ms. Mean channel differences remained 1.27–3.41. CPU reference, small-window DX12 and Vulkan, independent edits and recovery from minimization and full screen also passed on this Windows machine.

## Browse batch review and undo

Run `python tools/done_strip.py target/release/fastbridge.exe --large` to exercise a compact native window in an isolated profile. The test creates 802 independent PNG files from 24 small test patterns. It edits the first and last in Develop, returns to the last in Browse and applies a relative +5 Shadows adjustment to the middle 800. It verifies those settings in the preview index, inspects the undo journal, restores the 800 and checks that the index, active preview, selection, grid position and all 802 original hashes are intact. The default 24-photo run also checks that only the two targeted thumbnail entries can be evicted.

Five alternating Windows x64 trials per implementation used new profiles. Both builds used background work. The initial version queried each target recipe three times during review. The revised version validates the stored value directly and rechecks the approved targets inside the write transaction. Times span dispatch through the following UI update. The inspection step includes reaching an actionable review. Peaks are whole-process working sets through undo, in decimal MB.

| Settings lookup | Review median ms | Apply median ms | Inspect undo median ms | Restore median ms | Peak MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Three reads | 190.37 | 115.09 | 48.02 | 71.04 | 202.78 |
| Single read | 106.24 | 110.12 | 42.99 | 70.70 | 202.50 |

This measures local settings transfers on previously unedited targets. RAW decoding, full photo exports, physical drive removal and network latency require separate measurements. The review dialog remains modal. Quick Develop continues to apply small relative adjustments immediately.

### Settings with a separate Develop window

Add `--detached` to the large test above. The native test keeps the last photo in a separate editor, attempts to navigate to a reserved target during both writes and adjusts the unrelated photo during each operation. It verifies the unsaved value survives, the saved value remains unchanged and the original hashes still match.

Five Windows x64 runs with 800 targets measured median review at 106.38 ms, apply at 117.53 ms (104.19 to 128.19 ms), undo inspection at 39.84 ms and restore at 66.48 ms. The highest process peak through restore was 217.31 MB. These measurements cover settings on small PNG charts. They do not measure simultaneous full-resolution RAW processing or a speedup over the former synchronous path.

The UI checks reviewed paths and file identities in memory against open documents, unsaved drafts and approved Sync targets. The worker rechecks files before committing. The Browse progress dialog remains modal while the separate editor can update an unrelated document.

### Browse and export after the detached batch update

Repeated the [same-process test](#same-process-browse-and-web-export) on Windows x64 after adding detached batch reservations. The five rotating rounds covered 128 cached visits per condition per round. No input changed and the JPEG checks passed. Values are medians across the five rounds. Peak memory is the process working set in decimal MB.

| Activity | Median visit ms | p95 visit ms | Peak during visits MB | Five web JPEGs in seconds | Peak through export MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| Browse alone | 5.145 | 8.822 | 268.76 | — | — |
| Serial export | 5.550 | 9.206 | 325.27 | 10.882 | 456.90 |
| Scheduled export | 6.339 | 12.011 | 587.35 | 4.663 | 632.23 |

Keep scheduled export for this workload. The extra 175 MB over serial saved 6.22 seconds and added 0.79 ms to median navigation and 2.81 ms at p95. Ordinary Browse stayed below the 400 MB target. The test stops after export and does not measure subsequent idle recovery.

### Repeated web export and idle recovery

Run `python tools/web_browse.py target/release/fastbridge.exe --cycles 10` to keep one window open for ten scheduled five-photo batches. The test visits 128 cached paths during each batch, checks all 50 JPEGs against the first batch using the same profile timestamp exception, checks input hashes, waits 7 and 15 seconds after the last export and measures a final sweep. Peak working set and maximum explicit GPU wait are cumulative. Delivery and frame gaps are per sweep. Each batch must still be running at the last visit.

On Windows x64 the ten-batch run completed in 4.62–4.72 seconds per batch. Within-batch median navigation ranged from 5.16 to 6.37 ms with p95 from 11.24 to 12.26 ms. Peak working set reached 638.66 MB, fell to 250.66 MB after seven seconds and 250.59 MB after fifteen seconds. Resuming Browse measured 4.56 ms median and 8.54 ms p95, ending at 305.91 MB. Maximum explicit GPU wait was 1.71 ms. These timings end at the application frame and exclude physical display latency.

An earlier session failed the overlap condition at 128 visits. With `--visits 32 --cycles 10` it showed severe delays (34–78 ms sweep medians and a worst sweep p95 of 1,146 ms), a 721.90 MB peak and 299.95 MB after fifteen seconds. A three-batch repeat at 32 visits recovered to 4.26–5.05 ms medians. The cause remains open. Record system load and the new delivery, frame gap and wait diagnostics on recurrence. Avoid assuming that memory recovery alone guarantees interactive performance.

A subsequent single-cycle run used a freshly built Windows x64 release binary (SHA-256 `e43f826932a29cc2af0894a9a24ee5307103a7d98a94d2fca0a108e02bb6ee2b`) and the same 128-visit harness. The scheduled batch completed in 4.939 seconds; navigation median and p95 were 8.855 and 11.803 ms. The process working set peaked at 700.948 MB, then measured 314.52 MB after seven seconds and 316.78 MB after fifteen seconds. Resumed navigation median and p95 were 6.335 and 9.914 ms. The harness confirmed five output JPEGs and unchanged input hashes; a single batch does not compare JPEGs across batches. This mixed workload favors throughput and temporarily exceeds the 400 MB browsing target. This is one run under uncontrolled system load, excludes separate GPU memory, and does not resolve the intermittent long pauses.

A four-worker export candidate was compared with the existing three-worker scheduler in four fresh processes ordered candidate, baseline, baseline, candidate, each using `--cycles 3` and the same executable name. The six candidate batches completed in 3.695–3.893 seconds versus 4.661–4.855 seconds for baseline. Candidate navigation medians ranged from 11.056–14.726 ms and p95s from 16.388–18.636 ms, versus 8.707–9.210 ms and 12.166–14.249 ms for baseline. Peak process working set was 870.584–873.046 MB for candidate and 712.331–712.507 MB for baseline. Both returned to approximately 315–319 MB after fifteen seconds. Each process checked repeated output digests and unchanged input hashes; this did not compare outputs across builds. System load was uncontrolled and separate GPU allocations were excluded. The candidate was removed because it slowed browsing while raising peak memory. A scheduler that adapts to actual navigation might make the extra lane useful, but was not tested here.

### Workflow camera conditions

Workflow now tests rating, label and file type before opening a file for a camera condition. A dry run caches camera strings by input path so multiple branches and virtual copies can share the result. Classic TIFF and ORF use a primary-directory reader restricted to ASCII Make and Model tags. JPEG and other containers retain the EXIF library. No camera index is built in Browse.

A Windows x64 release microbenchmark ran ten passes over the public CR2, NEF, ARW and DNG samples per trial. Each pass reopened the four files and used a fresh cache. After one warmup, five alternating trials of a lowercase substring search for "e" returned 30 matches out of 40 for both readers. The original EXIF path took 153.47, 154.42, 153.88, 160.25 and 155.93 ms. The new path took 4.39, 4.67, 4.49, 4.77 and 4.76 ms. These are warm camera lookup times only. Complete dry runs also check destination and source identities, edits and collisions.

The Olympus E-P3 ORF was excluded from that timing comparison because the earlier reader missed it. The automated test checks the actual model strings on all five formats, repeated path lookups, an empty filter, inline TIFF values and malformed tag lengths.

### On-demand Browse metadata

The shared reader now extracts only the TIFF or ORF fields needed for Browse, File Info, capture grouping or Workflow. Browse still starts its background metadata pass on demand. The reader copies selected entries and values into a small TIFF buffer for the existing EXIF decoder. It follows at most one EXIF directory, skips values larger than 1,024 bytes and leaves other containers on the regular reader. Files with missing or malformed tags can have blank fields.

The release test compares displayed fields in all four modes against the complete decoder for the five public samples. For that reference only it normalizes the Olympus header in memory. An 8 KiB buffered reader counts bytes fetched, with an assertion of at most 96 KiB per sample per mode. This bound applies to these fixtures.

In a Windows x64 release microbenchmark the same four standard TIFF-based samples as the Workflow comparison were reopened ten times per trial. Each lookup formatted capture time, lens, model, ISO and aperture. After warming up, five alternating trials took 156.44, 170.58, 149.31, 158.07 and 150.45 ms with the full decoder and 5.63, 5.60, 5.01, 5.67 and 4.98 ms with selected fields. Those times exclude folder enumeration, local time corrections, sorting, thumbnails and display. Cold removable media need separate measurements.

### Import with two destinations and a Workflow dry run

The import handoff test supplies temporary source and destination paths and drives the real Scan source, List, Contact sheet, selection, Workflow and Copy and verify controls using synthetic pointer events. It checks both verified copies against each source at 100%, 125% and 150% scaling on a simulated 1350 by 720 screen. It also checks the narrow fallback. The test renames folders to simulate removal, verifies recovery from an unavailable Workflow preset and exercises a disconnected destination. Physical media and device pickers still need hardware testing.

For a native compact layout check, use a temporary profile with copies of the five public samples. Set GRAINSTRIDE_DIALOG_TEST=shoot, GRAINSTRIDE_SMALL_TEST=1 and GRAINSTRIDE_IMPORT_REVIEW_TEST=1 for the smoke run. This populates example Primary and Backup paths and enables the Workflow picker without launching a transfer. At 960 by 600 the five thumbnails, both review buttons, selected bytes per destination, Workflow picker and copy action were visible together.

### Second Browse window and Filmstrip preview

Run `python tools/pane_pairs.py <release-executable>`. A separate native Browse
window opens a saved Filmstrip layout. The test expands a RAW and JPEG pair,
collapses it, shows a saved RAW edit and falls back to RAW for a damaged JPEG.
It then alternates Space with Space or Escape to make ten round trips between
Filmstrip and Preview. Each transition checks that the same decoded pixels
remain available without launching another read. Closing a grid preview
releases it. The fixture checks source hashes on exit.

One Windows x64 run with the compact test profile measured 300.1 MB working
set after the 20 transitions, 372.8 MB peak and 255.9 MB private commit.
The test uses three copies of the Nikon fixture and five JPEGs on one
disconnected Windows desktop. It exercises application key handlers and
cannot establish physical display latency or mixed-DPI behaviour.

The second window can now request a larger preview when a resize or DPI
change would stretch a 1,024-pixel preview by more than 7.5% after fitting
both dimensions. The 2,560-pixel limit applies to the long edge. The current
photo stays visible until the replacement arrives. If the read fails,
**Retry higher resolution** retries on demand. Shrinking the window keeps
the better preview until the user moves on. The simulated DPI test uses a
1,600 by 900 PNG in a 900 by 610 point viewport. It removes the source before
enlargement, restores it, clicks Retry and verifies pixel buffer reuse on
subsequent scale changes.

### Starting prefetch before panel layout

Windows x64, DX12. The comparison uses 7054908 as the baseline and moves
the existing directional read ahead of panel layout. The worker limits,
cache sizes and memory pressure checks are unchanged. During the earlier
comparison with d4bbb83, cached p95 rose from 8.44 to 9.01 ms on 2,048
fixture entries and from 9.31 to 10.53 ms on a mixed folder. This prompted
the scheduling experiment. The second Browse window was closed in these
runs, so the measurements do not identify its DPI handling as the cause.

The real folder held 393 JPEGs and 55 RAWs, with pairing on. Two series of
five rounds started in opposite orders, alternating builds within each
series. Each pass visited the same first 128 entries. Each build had its
own fresh application cache per round and reopened it for the next pass.
Windows file caching was uncontrolled. The harness compared names, sizes
and modification times before and after each pass. It kept names out of
the results. Numbers below pool 1,280 visits per build and cache state.
Visit time ends at the second application frame checkpoint.

| Mixed folder | Median ms before / after | p95 ms before / after | Peak working set MB before / after |
| --- | ---: | ---: | ---: |
| Fresh | 18.42 / 18.85 | 82.33 / 84.80 | 326.90 / 326.81 |
| Reopened | 5.05 / 4.55 | 9.25 / 9.40 | 271.73 / 271.41 |

Cached median visit time fell about 10%. Fresh p95 rose 3%, while fresh
visits over 50 ms fell from 268 to 251. No cached visits exceeded 50 ms.
The median of the ten per-round cached medians went from 4.96 to 4.08 ms.
In a separate five-round run on 2,048 paths cycling through five public
RAWs the median of cached medians went from 5.22 to 4.30 ms and the
median of cached p95 values went from 8.66 to 8.59 ms.

For the frame check run the commands below, then swap the executables and
repeat. The single-build CSV format is unchanged. With `--compare`, the
last column labels the two builds. Each uses an independent profile.

```text
python tools/perf13.py old/fastbridge.exe new/fastbridge.exe --folder "<photo-folder>" --pairing on --rounds 5 --visits 128 --trace visits.csv > rounds.csv
python tools/rendered.py old/fastbridge.exe --compare new/fastbridge.exe --rounds 5 --visits 32 > frames.csv
```

All 1,280 synthetic Right Arrow visits on public RAW fixtures passed the
selection and pixel checks. Pooled keyboard-to-screenshot medians were
17.23 / 17.31 ms fresh and 10.96 / 11.02 ms reopened. Cached screenshot
p95 rose from 13.30 to 15.44 ms, concentrated in the last candidate
pass of the first series (15.21 ms median). Its median ranged from 10.48
to 11.06 ms across all five reverse-order rounds. The median of ten
cached p95 values was 13.13 / 13.38 ms. Keep tracking this variation.
The improvement demonstrated here is in ordinary cached traversal.
Screenshot delivery includes GPU readback and excludes physical display
latency.

## Lossless preview decoding on Windows x64

Compared the application at `213609d` with the revised packed preview decoder on DX12. A full input window allows three overlapping reads after one width check. The BMI2 decoder reconstructs eight pixels together and copies a partial block only at the end. Existing cache entries, colour handling, the read-ahead default of two, and memory limits stay unchanged.

For the isolated check, point `GRAINSTRIDE_PACKED_TEST` at a JPEG and run `cargo test --release --locked packed::tests::cached_image_timing -- --nocapture`. The test resizes to a 1600-pixel edge, encodes once, alternates scalar and dispatched decoding and checks all output bytes on every pass. Across five photographic previews and three alternating rounds the median of 15 dispatched timings fell from 1.421 to 1.089 ms. This measures decoding only. The width tests cover 729 width combinations and all eight final block lengths. Additional checks reject malformed full headers, truncated blocks and trailing bytes.

For ordinary Browse, two five-round series started in opposite orders. Each build visited 128 entries per round in a folder with 465 visible shots, RAW and JPEG pairing on. The harness compared names, sizes and timestamps after each pass. Each cell below pools 1,280 visits per build and cache state. The cache state describes the application cache. Windows file caching was uncontrolled.

| State | Median ms before / after | p95 ms before / after | Peak working set MB before / after |
| --- | ---: | ---: | ---: |
| Fresh | 48.58 / 42.98 | 171.52 / 170.13 | 362.38 / 370.59 |
| Reopened | 5.07 / 4.77 | 10.63 / 10.37 | 281.21 / 277.27 |

Cached medians moved from 5.37 to 4.72 ms in one series and from 4.73 to 4.90 ms in the other. The median of ten per-round medians moved from 4.83 to 4.93 ms. The pooled result is encouraging, with no consistent percentage gain across runs. Fresh visits still include expensive original reads and the timings vary too much to attribute their improvement to the decoder.

Five alternating rounds of `tools/rendered.py` with 64 visits passed all 1,280 frame checks on the five public RAWs. Pooled synthetic key-to-screenshot median / p95 went from 17.76 / 39.84 ms to 17.24 / 38.11 ms fresh and 11.22 / 15.02 ms to 10.79 / 12.96 ms reopened. Physical display latency and ARM64 speed remain unmeasured.

Two read-ahead experiments were discarded. Raising the default to three increased the paired-folder cached median from 5.27 to 5.91 ms. Retaining an extra completed reply with depth two also slowed cached visits in both test orders and one fresh run peaked at 659 MB. Neither scheduling change is in this build.

### Adaptive fourth export lane experiment

A temporary candidate admitted a fourth export worker after one second without keyboard, pointer, touch or wheel activity, and stopped admitting fourth-lane work when activity resumed. Already-running renders were not interrupted. Two release unit tests checked the quiet threshold and controlled worker admission/cancellation. The candidate was removed after measurement; production remains capped at three workers.

The native Windows release test exported 20 uniquely named copies of five public RAWs at 2,048 pixels, then began 32 synthetic Browse visits after two seconds of export. Three alternating baseline/candidate pairs yielded:

| Mode | Visit median ms | Visit p95 ms | Batch seconds | Process peak MB |
| --- | ---: | ---: | ---: | ---: |
| Three workers | 5.059, 7.053, 6.824 | 12.722, 11.725, 12.407 | 16.777, 16.557, 16.637 | 685.81, 685.81, 686.19 |
| Adaptive | 7.785, 6.221, 7.641 | 11.215, 9.831, 11.077 | 15.837, 15.856, 15.894 | 769.25, 744.80, 757.62 |

Medians across rounds were 6.824 / 12.407 ms, 16.637 s and 685.81 MB for baseline versus 7.641 / 11.077 ms, 15.856 s and 757.62 MB for adaptive. The candidate reduced batch time by 4.7% and p95 by 10.7%, but increased median visit time by 12.0% and median process peak by 71.8 MB. Output JPEGs matched across all six runs except the separately validated ICC creation timestamp; all input hashes remained unchanged. Existing applications and system load were uncontrolled. The 32-path fixture used copies because sandbox hard-link creation was denied. A priming pass preceded timing, but the per-visit cache trace was omitted because its delivery timing included the artificial idle interval. The test excluded physical input/presentation, separate GPU allocations, and memory recovery; three rounds are insufficient to establish general performance. The prototype patch and runner are preserved outside the repository in the workspace references folder.
