<p align="center"><img src="assets/fastbridge.png" width="104" alt="FastBridge icon"></p>
<h1 align="center">FastBridge Photo Viewer</h1>
<p align="center">A fast desktop photo viewer, built with Rust.</p>
<p align="center"><a href="https://github.com/miron-p/fastbridge-photo-viewer/releases/latest"><strong>Download for Windows x64</strong></a> · <a href="HISTORY.md">Development history</a> · <a href="LICENSE">MIT licence</a></p>

Open a folder and start reviewing photos. FastBridge uses embedded previews, a local disk cache and GPU rendering to keep browsing responsive. It works offline without an account, AI models or an Adobe subscription.

## Version 1.9.5 preview

[Download the Windows x64 preview installer](https://github.com/miron-p/fastbridge-photo-viewer/releases/download/v1.9.5/FastBridge-Photo-Viewer-1.9.5-x64.msi)

This preview improves the Develop history, comparison, repair and optics workflows, and adds reviewed XMP interoperability. See the [release notes](RELEASE-1.9.5.md) for what was tested and the remaining limits.

## Version 1.9.4 preview

[Download the Windows x64 preview installer](https://github.com/miron-p/fastbridge-photo-viewer/releases/download/v1.9.4/FastBridge-Photo-Viewer-1.9.4-x64.msi)

Press **W** to add or remove picks from the Working Set. Save a collection, search across folders and review Adobe XMP compatibility in File Info. Develop exchange is optional. Try it on copies first and read the [mask compatibility notes](MASK-XMP-INTEROP.md) before sharing edits.

## Version 1.9.3

Browse loads visible thumbnails in parallel, prepares nearby rows in memory and builds distant thumbnails on disk while idle. Develop can keep a matching preview visible while the full image loads. See [large-folder measurements and limitations](benchmarks/pipeline/remote03/README.md).

Use the Browse footer to resize thumbnails, switch between Compact grid, Thumbnails, Details and List, or hide captions with Thumbnails Only. Right-click a photo or the space between photos and choose **Sort by**. Import time uses the recorded FastBridge transfer time when available, falling back to the file creation time. Photos with neither date appear last.

## Identifying your build

The title bar shows the version and short Git revision. In any module, choose **Help → About FastBridge → Copy build info** to include the platform and build type in a test report. “Local edits” means the source differs from the displayed commit.

## Four modules in the development build

Menus stay at the top left. The four modules share the top row when space permits. Use the smaller row below to switch views. A single folder tab shares the Browse path row. Opening a second folder restores the tab strip. Use **+** to save a named view and **Views...** to manage it. The [2.0 plan](PLAN-2.0.md) lists the remaining work.

When creating or editing a view, the **Layout preview** diagram updates as you change settings. **Hold for original** compares it with the opening layout. **Restore** resets the draft settings and keeps the name. **Cancel** leaves the workspace alone. The illustration uses placeholders. Actual panels can collapse into drawers at laptop widths.

In Browse, **Remember current filter** saves search and filter criteria locally. Enable **Large preview** to remember the preview zoom as well. Both options start off. Recalling a filter keeps your current folders and client picks. Exported views omit the filter and preview zoom. A named **Review** view can start in Carousel or Survey with a chosen loupe magnification and linked panning. A **Compare** view can open two or four photos.

Use **Window → Second Content panel** to browse another folder alongside the first. Choose **Open in window** to move it to another display or **Dock in Browse** to bring it back. The two forms share a private **Views…** menu. Save a Grid, Details or Filmstrip layout with its thumbnail size, sort direction, names and badges. The saved layout leaves the current folder, filter and selection alone.

With RAW + JPEG pairing enabled, the second pane can expand a pair while the main grid keeps it collapsed. Click the stack badge or press **Ctrl+Right** to expand and **Ctrl+Left** to collapse. A collapsed pair shows the JPEG until the RAW is edited. Press **Enter** to open the pair in main Browse, then **D** to develop the RAW. Copying a collapsed pair includes both files. Expand first to copy only one.

To try two edits of one photo, open **Develop → History → Named versions**. Give each starting point a name and choose **Save now**. Choose **Edit copy** for one version and **Compare in New Window** for the other. You can also keep the working edit visible and choose **Window → Open version in New Window**. The second editor stays on that copy. Each window has its own adjustments, undo history and save action. Close the second window to save or discard just its changes. If another editor saved the same version, use **Save as new version** to keep both edits.

With several photos selected, open **Develop** and use **Page Up** or **Page Down** to move through the selection. **Done** saves the edits together and returns to the active photo in Browse. The grid keeps the selection and scrolls just enough to reveal that photo. If you switch the strip to **All** and finish on a photo outside the selection, Browse keeps the original shortlist and active photo.

In the detached Develop window, turn off **Follow Browse** to keep the current filmstrip while exploring another folder. **Page Up** and **Page Down** move through that strip. Choosing a different photo in the detached strip also turns off Follow Browse. Turn it back on to follow the current Browse selection. If opening a photo fails, check the filename in the window title before editing. Reconnect the drive and click **Retry** or choose another photo in Browse.

For a second-screen comparison, choose **Window → Preview source → Follow Browse pointer**. Pause over a thumbnail in the main Browse grid, Details or filmstrip. The preview changes without moving your selection. Move off the thumbnail to return to the selected photo. Middle-click the thumbnail while its preview is visible to lock it, then press **L** in Live preview to resume. Opening Develop in the main window follows that editor. A detached editor can stay open while you browse.

For two views of a single edit, choose **Window → Preview source → Edit in live preview**. Both views then share adjustments and undo history.

On a narrow screen, docking the second grid temporarily hides the inspector, then the folder sidebar if needed. Widen the window, detach the grid or close it to restore the saved panel widths.

* **Browse** a folder, select photos and press **D** to edit the selection. Space opens a preview. Select multiple photos and press **Ctrl+B** for the [Review carousel](WORKFLOW-1.9.md#review-and-shortcuts). Press **G** for Survey, click two images to compare detail and use **Link pan** to move both loupes. Enable **Follow selection** to inspect the same detail across a burst. **Delete** hides a candidate, **Backspace** restores it and **Enter** selects the finalists.
  * Open **Quick Develop** in Browse to adjust Exposure, Shadows or Warmth relative to each selected photo. Up to 24 photos update immediately. Larger selections open a review first. **Undo batch…** lists the photos in the last transfer across folders. Check the filenames and folders before restoring. Later edits, replaced files and unavailable photos block the entire restore. Reconnect missing drives and choose **Check again**. Older batches only recorded file size and modification time, so confirm those files yourself before restoring.
  * In Browse, **Review targets**, **Apply reviewed settings** and **Restore previous settings** run in the background. You can keep editing an unrelated photo in a separate Develop window. Finish any overlapping edits or Sync selections first. While settings are being written, Follow Browse pauses and Develop blocks switching to batch photos or saving a Sync. Choose **Cancel** or press **Escape** before the final save to roll back the batch. A slow drive may need to finish its current file check before cancellation takes effect. Wait for Browse or the review to return before closing the app.
  * **Previous…** starts a review from the last saved Develop settings in this session, including named versions saved in either window. Check the source filename and version above the review. The settings stay available if the source goes offline. The source path is excluded from the targets. Crop, masks and repairs start unchecked. Closing an unchanged working edit preserves the last saved version.
* **Develop** the photo. In Masking, choose **Float masks** to keep the layer list over the image. Use **Shift+↑/↓** to move between visible layers. **Shift+←** moves to the parent or collapses a group. **Shift+→** expands a group or selects its first component. Choose **Dock masks** or close the floating panel to return it to the right column. Hold a panel eye to see what that adjustment contributes. Alt/Option-click pins the comparison until dismissed. It has no effect on saved edits or exports. Use **Window → Preview source** to follow the focused editor or pin a clean preview to the main or detached Develop window for this session. To hold the displayed image while you edit another photo, press **L** in the live preview. Press **L** again to resume. Try the individual eyes under the Color Grading wheels. Above the adjustments choose **Vectorscope** or **Both** to see how hues cluster in the sRGB preview. Neutral colours sit in the centre. The optional Skin line is a visual reference.
* **Deliver** a selection. Use the project controls on the left to arrange photos, inspect the result in the centre and choose output settings on the right. **Open in Workflow** sends the current project order and uses the first photo as the active source. Drag photos on the bottom filmstrip to reorder them. Click to follow a photo to its page or double-click to inspect it. Drag the divider to resize the strip. **Book** shows a cover followed by facing pages. Its PDF saves one photo per page in project order, without private captions or filenames. Workflow captures the first photo’s active version on entry and resolves other named copies at dry run. If a named copy has changed, disappeared or came from a project without saved copy checks, confirm the intended version in **Project → Copy** before output. Rating and label conditions require all the inputs to be available in Browse.
* **Workflow** normally starts from Browse. Choose **Flowchart** to build parallel outputs. For example, add a PDF contact sheet alongside a resized JPEG branch. Click a step to edit it, disconnect a branch to skip it or drag a branch to change run order. Within each branch the processing order is fixed. Choose **Sync selected settings** to copy only the checked groups into the output while keeping each photo’s crop, masks and repairs. Use **Active global edits only** for consistent tone and colour without copying crops, masks or repairs. This replaces the target’s adjustments in the output copy. To include local edits, choose **All active edits including local tools** and review each affected target after **Dry run workflow**. Switch between **All edits** and **Globals only** to see how local edits fit. The comparison leaves the output unchanged. Approve from **All edits**, or use **Previous** to revisit the last approval. Placement previews show the developed photo before output sharpening, watermarks and page layout. Depth masks stay with their source image. Repeat the dry run if the file identity, size or modification time changes. Check destinations before starting. Choosing a view does not run the recipe.

For a second view of **the same edit**, open **Window → Preview source → Edit in live preview**. Choose Main Develop, Detached Develop or Follow focused editor. The preview has independent magnification and pan. Wheel or pinch to zoom relative to Fit, drag to move and double-click to fit. This magnifies the preview pixels. Use Develop for full-resolution inspection. Both windows edit the same Light, Color, Detail, Optics and Perspective settings and share Undo and Redo. Save or discard in the owning Develop window. Press **L** in the preview to freeze a reference and pause editing, then **L** again to resume. **Hide tools** restores the clean preview.

### Offer several edits of a photo

Save each look in **Develop → History → Named versions**. In Deliver, open **Edit** or **Copy** beside the photo. Click a version name to use it for that row, or click **+** beside the name to add a separate proof with a new number. For example, put a colour edit beside a monochrome version. Each keeps its own private caption and client selection. Once a number has been published, add a different look under a new number. You can still confirm a revision to the same named version.

The project can include those versions in a web proof, gallery, book or contact sheet. Use **Open in Workflow** for individual JPEGs and select **Document Name + Serial** to keep their filenames distinct. Keep a backup of the project before opening it in an older build, since earlier builds reject repeated source paths.

### Prepare a local site from Workflow

In **Workflow → Flowchart**, add **+ Client Proofing** for client selections or **+ Web Gallery** for a portfolio. Select **Conditions** to filter by rating, label, file type or camera. Click **Review in Deliver** in the graph to choose a separate empty destination folder. Site branches use each photo’s saved edit or selected named version. They omit export-only adjustments and the private workflow name. Shared recipes omit local destinations.

Choose **Dry run workflow**. For mixed workflows, run the image and PDF outputs first if needed. **Review … in Deliver** rechecks the matching files and opens one new private project. Save any existing project before switching. The handoff leaves originals and the destination untouched. Set a public title, check the desktop and phone layouts, then review and confirm local publication. Save the private project outside the site folder for client replies and subsequent updates. For further sites, return to Workflow and repeat the dry run. There is no automatic upload.

### Review a client's favourites

Open the saved project in **Deliver → Client Proofing**. In Settings, choose **Import favourites** for the returned JSON file or **Paste choices** if the client used **Copy choices**. Check the proof numbers, version names and incoming notes before clicking **Merge selected**. New picks start checked. Select **Update note** to replace a saved note. An empty note keeps the old text. A later reply adds to previous selections and leaves unmentioned picks in place. Save the private project again.

Use **Previous pick** and **Next pick** to inspect the chosen photos. A star in the proofing filmstrip marks client choices independently of photo ratings. **Favourites to Workflow** sends just those edits in project order. The first favourite becomes the active edit. Use each photo’s saved edits to keep individual looks. Review the dry run before writing any files. **Open all in Workflow** sends the entire project. Client notes stay in the private project.

Open documents and their filmstrip drafts check file identity before saving. Opening a second path to a file already in another editor focuses that window. Ordinary copies with their own file identity remain independent. This protection applies while a document is open. It does not merge old settings stored under different paths.

When two Develop windows are open, use **Sync from main** or **Sync to main** in the second window. The destination shows both filenames and lets you choose adjustment groups. Select **Preview result**, then use **Current** and **Result** to compare placement. To apply a crop, mask or repair, keep **Result** visible. **Escape** cancels the review and keeps the photo open. **Undo** reverses the transfer in the destination window. Both windows retain their copied settings.

By default, Sync takes a snapshot. If you edit the source during review, **Refresh source** takes a new snapshot while keeping your selected groups and offsets. Turn on **Follow edits** to do this after each completed change. An open Result preview updates automatically. Check the refreshed result before applying spatial edits. Switching photos, leaving the source copy or closing its window ends the link. You can still apply the last snapshot or cancel. The destination changes only when you choose **Apply settings**.

**Window → Window layouts** saves positions and views. Recalling a layout brings its minimized or full-screen companion windows back to their saved sizes. Other open editors stay open. Windows and Linux X11 can target displays and recover an off-screen studio window when another studio window is active. X11 needs RandR monitor support. On Wayland, window placement follows the compositor.

After undocking, use **Window → Bring windows here** to restore minimized companion windows, exit full screen on secondary windows and gather them beside the main window. Automatic recovery leaves minimized windows alone and keeps a full-screen companion in place if any part is still visible.

## FastBridge 1.9.1

In Develop, closing the window returns you to Browse. If you have unsaved edits, choose **Save**, **Discard** or **Cancel**. Use **File → Quit FastBridge** to leave the application. Finish a pending crop or virtual copy first.

Open **Import…** beside **Open folder…** to select a camera, card or folder. Choose the photos and destination, then start the import. The **Jobs** bar shows progress while you browse and edit. Open it to pause or stop individual transfers and inspect results. Regular photo exports can run alongside imports. Choose **Quit when finished** to let active transfers finish before closing. Reviewed Workflow and special delivery projects keep their own queues.

## FastBridge 1.9.0

In **Deliver → Project → Copy**, select a named edit to link it to the project. Its local identity follows a rename. If the edits change or the copy disappears, select the intended version again before output. Opening **Copy** refreshes a renamed label. Older projects keep their name and edit checks until you reselect the copy. A portable bundle creates separate copies when imported on another computer.

Use **Review local gallery…** or **Review local proof…** to see how many photos were added, edited, repaired or reused. **Changes only** limits the list to photos that need attention. Approval writes the site locally. See [reviewing changes](GALLERIES-1.9.md#review-a-local-site-in-the-20-development-build) for what remains in an updated folder.

**[Web galleries and client proofs](GALLERIES-1.9.md)** turn selected photos into a standalone website. Import client notes and choices, then deliver individual JPEGs or ZIP archives. Publish the output yourself. Private links and live submissions are a separate proposed milestone.

**[Work across a shoot](WORKFLOW-1.9.md)** with Survey, keyword painting and selective batch paste. Copy editing settings from the browser, editor or a [named virtual copy](VERSIONS-1.9.md). Preview placement for local edits and undo the last transfer. [Detail tools](DETAIL-1.9.md) include ISO interpolation, adjustable preset amount and limited embedded HEIC depth support.


This is a development build. The latest published installer may be older. For a specific commit, check its [native package build](https://github.com/miron-p/fastbridge-photo-viewer/actions/workflows/native.yml) for available artifacts.

Find tools by name or effect with **Ctrl+F**, show only **Changed** panels, inspect sharp edges with **Shift+F** and switch between RGB channels. For faster culling, enable **Label → Advance after keyboard rating or reject**. [Workflow guide](EDITING.md#v181)

Compare detail at 100%, protect highlight colour and refine repairs. [Editing guide and limitations](EDITING.md#v18)

Refine eyes and portrait masks from hand-placed anchors. [Editing guide and limitations](EDITING.md#v17)

Guide a foreground, sky or magnetic lasso selection. [Editing guide and limitations](EDITING.md#v16)

Shape tone, colour and detail inside a mask. [Editing guide and limitations](EDITING.md#v15)

Select connected colours with the wand or brush and refine the edges. [Editing guide and limitations](EDITING.md#v14)

Build [editable mask groups](MASKS-1.3.md) with brushes, gradients and colour or luminance ranges. Rename, hide and duplicate whole adjustments. Existing six-slot recipes still open. Keep a catalog backup before upgrading because earlier versions cannot read grouped edits. See the [browsing measurements](PERF-1.3.md) and [roadmap to 2.0](ROADMAP-2.0.md).

Version 1.2.2 adds Sigma X3F, Sinar STI, Raspberry Pi RAW, monochrome and selected JPEG XL DNGs, and faster Canon HDR previews. It includes the Nikon High Efficiency support introduced in 1.2.1. See the [camera compatibility report](RAW.md) and [third-party notices](NOTICES.md).

The [native build workflow](https://github.com/miron-p/fastbridge-photo-viewer/actions/workflows/native.yml) builds Windows and Ubuntu 24.04 on x64 and ARM64. For the [available packages](https://github.com/miron-p/fastbridge-photo-viewer/releases), select **arm64** on Windows on Arm and **x64** on Intel or AMD. Extract the portable ZIP to a writable folder for an isolated test. Keep portable.flag next to the executable. For Ubuntu use the [DEB guide](linux/README.md).

On Windows, **Preferences → Performance** shows the graphics adapter and backend in use. FastBridge tries DirectX 12 first. To try Vulkan, enable **Prefer Vulkan after restart**, apply the setting and restart FastBridge. If the preferred backend cannot initialize before the app opens, FastBridge tries the available adapters again. Driver performance varies by device. See the [Browse and Develop measurements](benchmarks/studio/README.md#graphics-backends-on-windows).

On touchscreens, pinch the thumbnail grid to resize images. In the Review carousel or Survey, swipe sideways on a card to navigate and spread two fingers to open a loupe. In the single-photo preview, swipe left or right at Fit, pinch to zoom, drag while enlarged and double-tap to switch between Fit and 100%. The editor and comparison views accept two-finger gestures. Enable **Preferences → Appearance → Larger controls for touchscreens** for bigger controls. Physical pen, touch and GPU behavior still needs checking on individual laptops.

## Browsing measurements for 1.9

Five paired Windows x64 rounds under the [same protocol](PERF-1.3.md#protocol) compared 1.8.1 and 1.9. Each build completed 2,560 selections over 2,048 paths made from five repeated public RAW fixtures. The system file cache was left intact. Results are medians of pass percentiles and maximum sampled working set. [Raw measurements](tools/perf19_windows_x64.csv)

| Version | App cache | Scan | Median visit | p95 visit | Peak MB |
|---|---|---:|---:|---:|---:|
| 1.8.1 | Fresh | 83.80 ms | 17.63 ms | 38.11 ms | 288.52 |
| 1.9.0 | Fresh | 84.74 ms | 17.81 ms | 35.63 ms | 286.10 |
| 1.8.1 | Reopened | 69.05 ms | 6.66 ms | 10.65 ms | 263.43 |
| 1.9.0 | Reopened | 73.24 ms | 6.78 ms | 10.65 ms | 267.51 |

Typical selection latency changed by less than 2%. Reopened scans took 4.19 ms longer in this series. Check this separately against a unique archive. The browsing measurement excludes active editing, export, VRAM and gallery generation.

## Browsing measurements for 1.8

Five paired Windows x64 rounds used the [1.3 protocol](PERF-1.3.md#protocol) with 2,048 paths built from five repeated public RAW captures, 256 visits per pass and separate profiles. Each build completed 2,560 visits. Values are medians of pass percentiles and maximum sampled working set. Times include presentation. The OS file cache was left intact.

| Build | App cache | Median visit | p95 visit | Peak MB |
|---|---|---:|---:|---:|
| 1.3 | Fresh | 17.21 ms | 38.20 ms | 275.36 |
| 1.8 | Fresh | 17.03 ms | 38.28 ms | 275.79 |
| 1.3 | Reopened | 6.59 ms | 10.98 ms | 261.55 |
| 1.8 | Reopened | 6.59 ms | 10.99 ms | 263.29 |

Browsing performance was similar within this run. [Raw measurements](tools/perf18_windows_x64.csv) cover browsing without edits on one PC. Unique captures, external drives, editing and export can use more time or memory.

A separate [1.8.1 verification run](tools/perf181_windows_x64.csv) completed three rounds using the same workload. Median visits were 17.51 ms fresh and 6.52 ms reopened. Maximum sampled working set was 274.48 MB while browsing. The separate Nikon editor smoke test reached 559.82 MB. The 400 MB target applies to browsing.

## Get started on Windows

Download the MSI and run it on Windows x64. The installer is unsigned, so Windows may show an unknown publisher warning. Use `Get-FileHash` on your downloaded MSI and compare it with the checksum for that version. The app needs the Microsoft Visual C++ x64 runtime and a compatible graphics driver.

Open **FastBridge Photo Viewer** from Start or the desktop. Choose **File → Open Folder**. Press **F1** to explore the shortcuts. You can also launch `fastbridge.exe "D:\Photos"`.

## What you can do

- [Browse and compare](BROWSER-1.0.md) in tabs, a filmstrip or full screen. Rate, label, filter and stack images.
- [Import from a card or camera](IMPORT-1.0.md) with verified copies. Source deletion is off by default.
- [Work with metadata](METADATA-1.0.md), XMP, keywords and [GPS locations](PLACES-1.0.md).
- Develop RAW files and JPEGs with curves, masks, [colour adjustments and lens corrections](COLOUR-1.0.md). The [RAW compatibility report](RAW.md) covers 28 tested extensions, including Nikon High Efficiency NEFs. Camera and codec support varies.
- [Merge photographs](MERGE-1.0.md) and [export batches](EXPORT-1.0.md). [Import supported Camera Raw settings](MIGRATION-1.0.md) as approximations. Compare critical edits before migrating.
- [Back up or restore the catalog](RECOVERY.md). Keep a separate backup of your originals.

## Upgrading from Grainstride

Close Grainstride before opening FastBridge. The existing Grainstride profile and cache paths and GRAINSTRIDE_* environment variables are retained for continuity. Portable profiles stay with their portable copy. Uninstalling via Windows Settings leaves the catalog and photo folders alone.

## Build from source

On Windows x64 install current stable Rust (MSVC), Visual Studio C++ Build Tools and a Windows SDK. Run in PowerShell from the project root.

```powershell
.\setup.ps1 -Samples
cargo test --locked --release
cargo run --locked --release -- "D:\Photos"
```

Omit `-Samples` to skip the five optional CC0 test photos from raw.pixls.us. The setup script verifies LibRaw and NASM downloads. See [Windows packaging](BUILD.md) for MSI instructions. See the [distribution and test plan](DISTRIBUTION.md) for other targets.

## Licence

Original code and icon under [MIT](LICENSE). See [third-party notices](NOTICES.md) for dependencies and data. FastBridge is an independent project with no affiliation with Adobe.
