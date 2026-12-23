# Large-folder preview and jump tests

FastBridge 1.9.2 local Windows x64 build on the Ryzen 5 PRO 5650GE with 32 GB RAM. This comparison uses 498 Nikon photos from one session plus two camera samples, 500 files in all, staged under numbered names on local storage. Windows file caching stayed enabled. Fresh means a new application cache.

## Remote experience in Bridge and FastBridge

Bridge 2027 and the new FastBridge build showed populated grids on the first capture after a jump to the area containing 388.NEF. FastBridge had previously shown [placeholders at the same location](../quiet02/remote.md). FastBridge showed the selected glacier and its metadata. Its footer reported 24 ms for that embedded preview. Bridge showed the selection and metadata, but the Preview pane appeared empty in the remote captures. Accelerated content may be missing in a remote capture.

The Bridge wheel jump and FastBridge scrollbar jump took 668 and 620 ms respectively from input submission to screenshot return. These times include remote input, capture and transport, with different window sizes and tile counts. They cannot establish an application speed ranking or rule out brief placeholders. Bridge was already open at 2,235 MB, reached 2,559 MB sampled working set and settled near 2,449 MB. It continued doing background work for roughly two minutes. This was an existing process with prior cache history. The FastBridge native tests below used fresh processes.

A stale “Select a supported photograph first” message still appeared above a valid selection in FastBridge after path entry. It did not prevent browsing.

## Changes and checks

* Up to four workers fill a visible batch of 24. Heavy decoders share a single lane. A disjoint jump cancels obsolete thumbnail requests. A synchronous codec call may still need to return.
* The selected preview can overlap a small group of lightweight tiles. Predictive reads of compact Windows previews can overlap through 355 MB when recent reads were slow.
* Idle disk preparation visits the start, end, midpoint and other regions in blocks. Interrupted disk batches resume. Nearby rows use the memory cache. Edited images are excluded from speculative disk rendering.
* Smaller embedded JPEGs can supply the grid and compact browser preview. File bounds, orientation, dimensions and aspect ratio are checked, with fallback to the main preview. The full RAW editing and export paths are unchanged. The optional Nikon fixture test compared 31 eligible preview cases with the main image on a reduced grid and checked original dimensions. It does not establish exact pixel or color equivalence.

## Remote measurements

**No quiet run was admitted.** CPU averaged 10.44% and peaked at 15.25% in the rejected interval. Results below include remote desktop activity. They are diagnostic, unsuitable for marketing claims. The comparison build was the previous local Instant Preview ZIP. The new build was tested before the version bump to 1.9.3.

[Worker timings](jump.csv) cover eight 24-photo requests with each page starting without RAM tiles. The first uncached tile arrived in a median 6.2 ms and all 24 in 29.8 ms (worst 57.3 ms). Preparing disk thumbnails for all 500 photos took 2.85 seconds. All 500 cache entries decoded correctly. A page from disk took a median 7.9 ms. These measurements exclude GPU presentation, user input, initial idle delay and scan time.

The [scroll sequence](scroll.csv) used 500 ms pauses with disk caching disabled. With prediction on, 16 of 18 transitions had all 24 positions available immediately versus 4 previously. The jump to position 288 took 24.8 ms versus 523 ms. Returning to the beginning took 26.1 ms versus 434 ms. The previous binary ran first and can have warmed the OS file cache. The older harness did not record first availability. The [34-file grid](../quiet02/formats.csv) covered the same file types as the earlier trial. The current worker delivered all 34 in 918 ms and then 10.3 ms from disk.

[Native results](native.csv) use the old, new, new, old order for profiles 1–4 (500 photos), then new and old for profiles 5–6 (34 files). Each profile ran once fresh and reopened. On 500 files, mean uncached foreground delivery fell from 49–52 ms to 8–21 ms. Peak working set stayed below 352 MB on the new build. The mixed fresh run peaked at 457 MB. Some visits stalled for hundreds of milliseconds, especially on the new build's warm runs. Its warm median was 2.04–2.06 ms versus 1.55–1.65 ms previously. Long gaps between UI frames coincided with slow delivery. The cause remains unconfirmed. Recheck with a quiet desktop before tuning further.

To reproduce, use the optimized ignored tests scrolling_session and distant_pages with FASTBRIDGE_SESSION set to a disposable folder of exactly 500 images. Use an empty GRAINSTRIDE_CACHE_HOME for distant_pages. For native runs use GRAINSTRIDE_BENCH=1, GRAINSTRIDE_VISITS=500 and FASTBRIDGE_VISIT_TRACE=1, with isolated GRAINSTRIDE_DATA_HOME and GRAINSTRIDE_CACHE_HOME. No photo assets are included.
