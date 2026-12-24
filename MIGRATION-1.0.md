# Moving a shoot from Adobe

1. Back up the FastBridge catalog and the original files with their XMP sidecars. Keep your existing Adobe collection until you have checked representative photographs. If edits exist only in a Lightroom catalog, first save them to XMP using the source application. FastBridge does not read Lightroom databases.
2. Open the folder, select the photos and choose **File → Adobe Migration Report…**. This explicit scan reads XMP even when automatic XMP reading during browsing is disabled. A matching sidecar takes precedence over an embedded packet. Resolve ambiguous stems before importing RAW and JPEG pairs.
3. The **Mapped** tab lists transferable edits with no reported omissions. **Partial** means the file also has unsupported fields, such as a mask or camera profile. **Unavailable** includes missing, invalid, already rendered, neutral and protected recipes. Click **Details** for a full explanation. **Save full report** creates a new text file containing file paths and the scan results.
4. Choose individual rows or **Select mapped edits**. To select all partially supported edits, switch to Partial and choose **Select partial edits**. Changing the tab clears the selection. **Review imports** lists every path and the number with omissions. **Confirm import** rechecks the sources and writes only new catalog recipes in one transaction. Originals and XMP remain untouched. Adobe history, virtual copies, catalogs, collections and presets are excluded.
5. Check the result in FastBridge Develop with D or Ctrl+R. Compare against a copy exported by Adobe at the same size, colour space and crop. Review skin tones, highlights, shadow detail and saturated colours. Keep rendered reference files for edits that must retain their appearance.

## XMP settings and writing back

In **Settings → Metadata**, Read XMP and Adobe sidecar naming for RAW are on by default. **Include compatible Develop settings when writing XMP** is off by default. **Offer saved XMP Develop settings when opening Develop** is on by default and can be disabled. Opening Develop with D or Ctrl+R may show a nonblocking notice when saved XMP settings are found and no local FastBridge recipe exists. Choose **Review when back in Browse** to queue the Adobe Migration Report, or **Continue**. The notice never applies edits automatically.

Select photos and open **File Info** with Ctrl+Alt+Shift+I to review an explicit XMP write. Its **Also write saved Develop settings** checkbox starts from the preference. Review the paths and changes before confirming; supported Adobe fields are updated when selected, while unsupported masks and profiles are preserved rather than translated. XMP writes and migrations are separate operations. FastBridge stores a native recipe in the packet for an exact FastBridge round trip when the corresponding Adobe settings remain unchanged; otherwise the report uses compatible Adobe settings and reports limitations. `.acr` files are not modified.

When writing ratings, labels and keywords, FastBridge blocks the write if the existing or proposed XMP contains more than 1,024 flat and hierarchical keyword entries combined. The count is conservative and includes duplicates. This prevents a browsing limit from silently removing keywords. Snapshot metadata is not treated as the current photo's metadata.

The write review flags active FastBridge-only global adjustments, including parametric curves, Point Color, finish effects, retouching, rotation, lens or perspective corrections, chart calibration, RAW highlight recovery and the Standard profile selection for RAW files. These remain in the native FastBridge recipe but are not translated into Adobe settings. Adobe may also apply unsupported settings already present in the packet, so compare the result in Adobe before relying on its appearance.

If Adobe settings have changed since a FastBridge recipe was written, FastBridge blocks replacement by a different recipe when the earlier one contains native-only global adjustments or masks, or a crop or white-balance adjustment. Crop and white-balance protection is conservative even when those settings could have been translated. Preserve or recover the earlier recipe before proceeding.

| File | XMP write behavior and Adobe interoperability |
| --- | --- |
| Proprietary RAW | Adobe naming uses `filename.xmp` when ownership is unambiguous. An existing `filename.ext.xmp` conflicts with that choice and must be resolved before writing; it is not silently replaced. |
| DNG | Sidecar writing uses the same RAW naming rules. Configure Adobe to read DNG sidecars; Adobe may otherwise use embedded settings. |
| JPEG / TIFF | FastBridge uses private `filename.ext.xmp` sidecars; Adobe does not automatically read these private sidecars. |

Ambiguous same-stem files are protected rather than guessed. Transfer is not a guarantee of matching renders: see the matrix and restrictions below and compare important photos. Adobe documents its [Camera Raw XMP namespace](https://developer.adobe.com/xmp/docs/xmp-namespaces/crs/), [Camera Raw settings storage](https://helpx.adobe.com/ca/camera-raw/desktop/get-started/overview-and-setup/camera-raw-settings.html), and [Lightroom Classic XMP files](https://helpx.adobe.com/lightroom-classic/desktop/organize-photos-in-lightroom-classic/create-xmp-acr-files.html).

## Undo a trial migration

Select the imported photographs in the browser and reopen the report. Choose **Undo imports** and check the files to restore. Review the list, then confirm. The catalog tracks which imported recipes have stayed untouched, even after reopening FastBridge. Editing, replacing, deleting or relinking a recipe invalidates its undo entry. If any selected record changes after review, the entire undo is cancelled. Only the imported recipe is removed. Original photos, marks, XMP and other edits stay intact. Imports from builds without this tracking need your catalog backup.

## What transfers

The importer recognizes Exposure, Contrast, Highlights, Shadows, Whites and Blacks from Process 2012, Saturation, Vibrance, sharpening amount, radius, detail and masking, luminance and colour noise reduction, Texture, Clarity 2012 and Dehaze. It also recognizes the eight HSL colour bands, split-toning shadows and highlights, midtone and global grading, four grading luminance controls, blending and balance.

RGB, red, green and blue Process 2012 point curves are resampled onto FastBridge’s nine knots. Steep or densely spaced control points may look different. Colour rendering and slider response differ between engines. Unrotated normalized crops transfer approximately for RAW files with a confirmed upright camera header. Validate edges because decoders can use different sensor bounds. Adobe profiles, lens profiles, unsupported masks, healing, rotated crops and unrecognized fields remain in the source packet. Local adjustments are never treated as global sliders.

Camera Raw's Glow effect has no FastBridge equivalent and is not rendered by FastBridge. Keep an Adobe-rendered reference when the appearance matters. The report lists unrecognized Camera Raw fields, but Glow's XMP representation has not been independently verified here; do not rely on the report to identify every Glow edit.

### White balance and exposure

**As Shot** keeps the decoded camera balance even when Adobe also records numeric Temperature and Tint values. The Exposure 2012 slider transfers independently in stops. FastBridge does not add the DNG BaselineExposure tag to this adjustment. Decoder brightness and highlight handling may still differ.

For supported sensor DNGs, the importer estimates the as-shot white point from AsShotNeutral and the two camera colour matrices. The report shows the estimated starting point and the requested temperature and tint. The importer converts the target into relative red, green and blue gains. FastBridge applies its controls after decoding, so the resulting sliders and colours are approximate. Check skin, neutral grey and highlights against an Adobe export.

This paired transfer requires a three-channel DNG calibrated for illuminants A and D65 in that order, unity analog balance and no additional camera calibration transform. Both white points must be within 2500–10000 K and ±80 tint, with gains that fit the editor. An unsupported DNG pair is reported and skipped together. A rendered D50 white point in a lossy LinearRaw DNG does not establish a sensor neutral. Standalone tint, incremental tint and tint in other camera formats remain unsupported. A standalone 2000–25000 K target can transfer as a relative temperature when a usable header reference exists.

In two DJI FC220 sensor DNGs the matrix estimates were approximately 5604 K / +4.8 and 4864 K / +8.2. The corresponding embedded Adobe As Shot values were 5600 K / +5 and 4850 K / +8. This compares white point metadata only. The bundled Pentax K-7 DNG supplies a second camera for checking neutral round trips and independent exposure transfer.

### Local masks

**Details** and **Save full report** identify each correction by its position in the XMP list. When present, they show the correction name, first mask name and mask type. Skipped entries show the first reason the importer could not transfer them, such as multiple paint strokes, unsupported effects, unsupported combinations or out-of-frame coordinates. The report details up to 32 entries rejected during list parsing per file and counts the remainder. Names are shortened to 48 characters. Invalid list structures may only have a list-level explanation.

Up to 128 independent corrections can transfer from a single XMP correction list on upright RAW files. Eligible masks include ordered linear and radial components, up to 15 embedded paint/erase strokes sharing a 64-point budget, standalone luminance ranges and a subset of imported colour ranges. See [desktop test results and limitations](MASK-XMP-INTEROP.md). Linear gradients require distinct normalized full and zero points. Version 2 radial gradients require an explicit inside/outside flag, a finite rotation, default midpoint and roundness, signed normalized bounds from −8 to 9, known image dimensions from EXIF or the RAW header and an axis ratio from 5% to 200%. FastBridge converts the normalized bounding box into a pixel-space ellipse. Check the center, feather, direction and edges against an Adobe reference. XMP geometry, feather and rendering are approximate.

Supported local effects are Exposure 2012 within three stops either way, saturation, contrast, highlights, shadows, temperature and tint. The report lists each transferred layer separately, including when there are no global edits. A correction with another active effect, unsupported brush or combination, invalid coordinate, nonstandard blend mode or unsupported structure is skipped as a unit. Ambiguous correction lists, rotated crops, unknown orientation and unsupported perspective transforms prevent gradient transfer. Original files and XMP retain every source edit.

The [XMP interoperability notes](https://github.com/whitmanjack/lightcraft_lightroom/blob/main/docs/xmp-interop.md) describe local slider scaling. The [radial compatibility notes](https://git.aesthetiful.com/storytold/lightcraft/commit/b5169e907c26fb09d6a649b9f2c39c068d85f191) discuss radial version differences. [An annotated Lightroom example](https://blog.schlotz.net/know-your-masks/) illustrates the nested correction format.

Ratings, labels and keywords have their own **Read XMP** preference. See [File Info](METADATA-1.0.md) before writing any changes back. On a machine with a detected Photoshop installation the File menu and the browser context menu can open original files directly. Export an edited copy first to pass FastBridge rendering to another application.

## Visual checks

Compare a few representative renders before migrating a large shoot. Check contrast on DNG files, the strength of lifted blacks and vibrance on skin and dark colours. The comparison used one scene per family. Preserve rendered references for critical edits.

## XMP subject safety

XMP packets with conflicting RDF subjects or xml:base are rejected. Export and metadata editing support a single named RDF subject and split descriptions for the same subject; unsupported named resource types are rejected. Privacy cleanup continues to reject named subjects because their identifiers may themselves disclose personal data. These restrictions prevent changes to unrelated resources.

### Concurrent sidecar writes

Close or pause Adobe applications and any sync or metadata tools that may write the same sidecar while saving from FastBridge. FastBridge checks for changes immediately before replacing an existing sidecar, but the check and replacement are separate operations: another writer can still change the file in between and have that change overwritten. The `.bak` file contains the sidecar captured before this save; it cannot recover a later concurrent change and is not a substitute for an independent backup. Review any reported conflict and reopen File Info before retrying.
