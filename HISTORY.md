# Development history

FastBridge began as Grainstride. This timeline summarizes the original local milestone reports. The first preserved source snapshot is tagged [grainstride-1.0.1](https://github.com/miron-p/fastbridge-photo-viewer/tree/grainstride-1.0.1). Earlier work was outside Git. The milestones below describe development and do not imply separate public releases.

| Version | Milestone |
| --- | --- |
| 0.0 | Native Windows prototype and hardware feasibility tests |
| 0.1 | Rust desktop browser, folders, RAW previews and thumbnails |
| 0.2 | Full-screen review, zoom, caching and memory budgets |
| 0.2.1 | Large archive browsing and handling damaged images |
| 0.3 | Ratings, colour labels, keywords, XMP reading and filtering |
| 0.4 | Filmstrip, comparison, stacks and batch actions |
| 0.5 | Basic RAW development, histogram and workspace changes |
| 0.6 | GPU adjustments and non-destructive editing of RAW and rendered files |
| 0.7 | Lens and detail controls, panels and appearance preferences |
| 0.8 | Masks, curves, straightening, loupe, clipping warnings and export presets |
| 0.8.1 | Channel curves, colour mixer, grading and split toning |
| 0.8.2 | Browsing regression analysis and preview work |
| 0.8.3 | Reorganized editing panels and save options |
| 0.8.4 | Tone and mask refinements |
| 0.8.5 | Editing comparisons across five RAW families and timing tests |
| 0.8.6 | Full-size JPEG throughput and camera colour work |
| 0.8.7 | Faster cached browsing, more lighting tests and camera/card import |
| 1.0–1.0.1 | Migration, recovery, desktop workflows, Windows and experimental Linux testing, cache tuning |
| 1.1.0 | FastBridge Photo Viewer branding, Windows resources, installer and first public repository |
| 1.2.0 preview | Native Windows and Ubuntu packages for ARM64 and x64, touch gestures and larger controls |
| 1.2.1 | Nikon High Efficiency and High Efficiency★ NEFs, wider RAW recognition and iPhone DNG tests |
| 1.2.2 | Sigma X3F, Sinar STI, Raspberry Pi RAW, monochrome and JPEG XL DNG support, Canon CR3 HDR previews and searchable camera catalog |
| 1.3.0 | Named mask groups, source-based range selection, bounded history and paired browsing benchmarks |
| 1.4.0 | Select connected colours with the wand or brush and refine the edges |
| 1.5.0 | Shape tone, colour and detail inside a mask |
| 1.6.0 | Guide a foreground, sky or magnetic lasso selection |
| 1.7.0 | Refine eyes and portrait masks from hand-placed anchors |
| 1.8.0 | Compare detail at 100%, protect highlight colour and refine repairs |
| 1.8.1 | Tool search, changed panels, focus peaking, channel previews and optional rating advance |
| 1.9.0 | Client galleries, selective transfers, named versions, Survey, adaptive detail and embedded depth |
| 1.9.1 | Camera Raw close confirmation, padded curve endpoints and laptop panel layout fixes |
| 1.9.2 | Development preview of Browse, Develop, Deliver and Workflow with linked native windows, Quick Develop and off-canvas gradients |

## Historical browsing measurements

Grainstride 1.0.1 visited 1,024 photos twice in the same external-drive archive on one Windows PC. The second pass reused the preview cache. The test disabled cross-window catalog polling. These are historical observations from that setup. Individual drives, files, OS caches and competing tasks affect the results.

| Pass | Median preview ready | Median full visit | Full visit p95 | Peak working set |
| --- | ---: | ---: | ---: | ---: |
| Fresh | 17.81 ms | 26.40 ms | 159.77 ms | 324.3 MB |
| Reopened | 2.02 ms | 8.66 ms | 13.87 ms | 267.5 MB |

400 MB is a soft browsing target. Full-resolution editing, merges and exports can use considerably more memory.
