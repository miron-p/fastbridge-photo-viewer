# Point Color and preview testing

This local Windows preview builds on the [Bridge preferences comparison](PREFERENCES-AND-COLOUR.md). The earlier single-sample limitation and several preferences have changed.

## What to try

1. Open Develop > Color Mixer > Point Color. Pick a saturated area, change Hue, then use **+ Sample** to add another colour. Up to eight swatches can be selected independently. **Resample** moves the selected correction to another colour. **Reset** resets its controls. **Remove sample** removes only that swatch.
2. Select **Visualize Range**. Colours outside the selected range turn grey, with a soft transition reflecting the same weight used for adjustment. Switch between swatches and change Range and Variance. All samples evaluate the same input after the eight-band mixer, so a hue change from one sample cannot move a pixel into a second sample. Overlapping corrections add and are clamped. Neutral pixels are protected.
3. Check Before, return to the edited photo, save, reopen and export. The visual aid belongs to the preview request. A separate clean render supplies the histogram and saved preview. The diagnostic can cost more CPU during a drag.
4. In Browse try the footer preview menu. **Fast** prefers embedded previews and targets 1024 px in the normal grid. **Auto** also accounts for display scale. **HQ** requests up to 2560 px and renders unpaired RAW files using the default processing recipe, with separate cache keys and no speculative RAW prefetch. Review can use 2560 px regardless of grid preference. Saved edits and paired JPEGs retain priority in all three modes. HQ applies to the selected preview. It does not rebuild every thumbnail from the sensor.

## Alt or Option

| Where | FastBridge behaviour |
|---|---|
| HSL slider or targeted adjustment | Isolate the adjusted hue family while dragging. Neighbouring colours fade according to the mixer weights. |
| Point Color | Temporarily visualize the selected range with the pointer over the panel. The checkbox also works independently. |
| Whites, Highlights or Exposure | Show bright clipping by channel. |
| Blacks or Shadows | Show dark clipping by channel. |
| Sharpening Amount, Radius or Detail, Masking | Show greyscale, edge detail or the sharpening mask respectively. Inspect at 100%. |
| Grading wheel | Fine movement at one fifth speed. Shift locks hue and Ctrl or Cmd locks saturation. |
| Mask brush | Temporarily erase with the erase tip. |
| Corrections | Reposition the source for a selected repair. |
| Panel eye | Pin a temporary bypass with Alt-click. |

The diagnostic preference governs transient colour and slider previews. Other gestures remain tool-specific. Adobe references include [Camera Raw Mixer and targeted adjustments](https://helpx.adobe.com/in/camera-raw/desktop/using/make-color-tonal-adjustments-camera.html), [Lightroom Point Color](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/color-mixer.html), [sharpening](https://helpx.adobe.com/camera-raw/desktop/using/sharpening-noise-reduction-camera-raw.html) and [Bridge previews](https://helpx.adobe.com/bridge/desktop/workspaces-and-panels/adjust-content-panel-display.html). The gestures above are based on FastBridge code and documentation review. A live, gesture-by-gesture Adobe match has not been established.

## Settings and status

* **Import** offers Ask, Open Import and Off on Windows. The initial AutoPlay setup offer can appear first. No mode automatically copies or deletes photos. Windows AutoPlay is controlled separately.
* **Thumbnails** supports two caption choices and hover details. Camera information appears when available. Caption fields use existing data or the existing background metadata reader.
* **Metadata** offers All, Photo and Ratings only, hides the empty photo summary by default and lets you rename the five labels. The names apply to future assignments. Existing labels are preserved. It does not remap an archive or write sidecars when you change a name.
* **Performance** controls preview mode, recent decoded RAW reuse and one-at-a-time export. Jobs has active, queued and paused counts with Pause all and Resume all for jobs supporting those actions. Import and export retain separate scheduling. A universal worker quota across every Workflow operation is still pending.
* **Check usage** reads cache headers on a worker. **Clear large previews** removes full preview proxies while retaining thumbnails. It clears the hot preview and recent RAW caches. Shared preview storage includes Deliver previews. Clearing does not affect photo originals.

On the inspected PC Bridge showed 7 items, 4 hidden, 1 selected and 18.76 MB. The Metadata panel held the camera data. The Bridge mosaic menu offered embedded, standard and monitor sizing, standard or high quality, on-demand or always-generate, 100% previews and transparency controls. Lightroom Classic displayed folder, 774 of 775 photos, one selection, filename, virtual copy and filter state in the filmstrip header. FastBridge combines available file and exposure data with counts, truncating the summary with a hover fallback. The selected file size is not a sum across a selection.

## Performance evidence and limits

The optimized Windows test used a Nikon Z f NEF from the study folder. Each process decoded the source, rendered a 1600 px CPU preview, retained the decoded pixels, checked file identity and rendered again. It verified identical pixels, rejection after a stamp change and pressure eviction. These are isolated renderer timings with the OS file cache left alone. There is no comparable Adobe timing in this test.

| Run | Decode plus render | Reuse plus render |
|---|---:|---:|
| 1 | 3.712 s | 187 ms |
| 2 | 3.873 s | 173 ms |
| 3 | 3.728 s | 186 ms |

These initial runs used the decoder's default sensor options. The repository test now derives sensor settings from the default Develop recipe for future runs. The test bypasses window creation, GPU upload, database lookup, user interaction and real application eviction. Do not publish these as end-to-end speed claims.

Each retained sample source used 146,991,360 bytes. The cache keeps at most two recently closed RAW sources, 160 MiB per source and 288 MiB combined. Lookup requires matching path, file identity, size, modification time and sensor settings. Entries expire after 60 seconds with cleanup every five seconds. Browse trims when the measured working set exceeds 385 MB on Windows and Linux. A missing, evicted or changed source still requires decoding. Memory during active editing can exceed the browsing target.

Visible thumbnail requests now share a worker for up to eight tiles. It checks an 8 ms budget between tiles, so a single expensive file can still take longer. Further measurements should cover first screen, warm scroll, interrupted scrolling, HEIC folders, camera imports, actual memory and cold versus warm Develop in the native UI.
