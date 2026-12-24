# Mask and XMP interoperability research

## Luminance and mixed masks

Use **Adobe Migration Report → Details** to inspect named masks, component types and unsupported selections. An available ACR companion only means a file exists. FastBridge does not load it during browsing or substitute a whole-image selection when a mask is unavailable.

On eligible upright RAW files, a standalone version 4 luminance range with Type 2, SampleType 0 and four ordered bounds can be imported approximately. FastBridge rounds the handles to whole percentages and uses its own luminance calculation. For example, 0.633676, 0.883676, 1 and 1 map to 63, 88, 100 and 100. Adobe can apply an image-specific luminance mapping, so compare overlays before relying on precise edges.

To share an exposure change, keep the imported range and inversion unchanged and write the saved master from **File Info**. The original component XML retains its exact precision and sample information. Changing a handle writes updated bounds to the supported Adobe selection. Standalone luminance selections can also be created or edited. Newly sampled colours stay in the native recipe.

## File handling

Browse copies verify staged files before publishing them. A recoverable failure rolls back only matching files created for the current photo family. Completed families remain available. Check the destination after a crash, disconnection or a warning about retained files. This is separate from camera import.

The developer diagnostic supports `cargo run --offline --example fastbridge-acr -- photo.acr photo.xmp --extract-tiff empty-folder`. It copies validated TIFF containers to new files. It does not interpret compressed pixels or identify repair patches as selections. See [the diagnostic guide](examples/fastbridge-acr.md).

Adobe describes Camera Raw settings in its [CRS namespace](https://github.com/adobe/xmp-docs/blob/master/XMPNamespaces/crs.md), and explains [where settings are stored and how XMP sidecars travel with RAW files](https://helpx.adobe.com/my_ms/camera-raw/desktop/get-started/overview-and-setup/camera-raw-settings.html). Its published namespace listing is not a complete specification of every modern mask or ACR resource. JPEG and TIFF settings may be embedded; extracting XMP for diagnostics does not change the original.

The local Portrait and Study fixtures contain ACR resource identifiers matching `crs:pm_patch` values in their corresponding XMP by exact ID. Their bounded TIFF directories describe RGB resources with compression 52546. These are associated with patch references in these examples; this evidence does not establish that they are mask alpha data or define the resource format generally. The read-only `fastbridge-acr` example reports bounds, TIFF tags and exact matches without decoding pixels or inferring mappings by list position. Fixture sizes, structures and identifiers are observations, not a format specification.

[LrGeniusAI's documentation](https://github.com/LrGenius/LrGeniusAI/blob/main/docs/wiki/Help-AI-Edit.md) describes using Lightroom's own AI masks through its Lightroom workflow. That does not demonstrate a standalone writer for Adobe AI masks or establish binary compatibility for third-party masks.

FastBridge transfer is limited to the supported subset documented in [MIGRATION-1.0.md](MIGRATION-1.0.md). Preserve unsupported content and verify output visually in the target application. A structurally valid XMP packet, a matching resource ID or a successful save alone does not demonstrate equivalent rendering. Results depend on source image, geometry, processing and application version. No claim is made here about AI-mask reconstruction, ACR decoding, or complete Adobe interoperability.

## Live check on 24 December 2026

A FastBridge test invoked the production sidecar exporter with two procedural masks and an upright Nikon D40X NEF. The test used separate local copies. The FastBridge steps ran through Rust code, while the Adobe checks used the installed desktop applications. No original photo was edited.

| Application | Observation | Saved change |
| --- | --- | --- |
| Lightroom Classic 16.1 | Add in place showed Sky and Oval. Selecting Oval exposed Radial Gradient controls, +0.80 EV and Feather 60. | Changed Feather to 29 and saved metadata to the NEF sidecar. |
| Bridge 17.0.2 with Camera Raw 19.1 | A fresh copy showed both masks. Sky had editable linear boundaries and +1.00 EV. | Set Sky to −1.00 EV and clicked Done. The sidecar stored −0.25 in LocalExposure2012. |
| FastBridge back to Camera Raw 19.1 | FastBridge read the Lightroom change, set Oval to +1.20 EV and re-exported. | Camera Raw showed the editable ellipse with Feather 29 and +1.20 EV. |

The two correction IDs and two component IDs survived both Adobe saves and the Lightroom-to-FastBridge re-export. The observed exposure conversion for these examples is EV divided by four. A handle drag did not establish a geometry change. Pixel matching and transformed photos still require separate testing.

To run the local regression, set FASTBRIDGE_ADOBE_MASK_READBACK to the folder containing Geometry.NEF and ACR.NEF with those respective Adobe saves. Run `cargo test genuine_adobe_sidecar_reimport_and_reexport -- --nocapture`. The test skips the file checks when this variable is absent. Keep these photos and Adobe packets outside the repository.

## Further desktop tests on 24 December 2026

FastBridge generated three corrections on copies of an upright Nikon NEF and a Canon CR2. Both Lightroom Classic 16.1 and Camera Raw 19.1 in Bridge 17.0.2 displayed the brush, a four-component mask and a rotated ellipse. All original RAW bytes matched after testing. These tests use the production Rust exporter and importer, with manual checks in the Adobe applications.

| Feature | Evidence and limits |
| --- | --- |
| Rotated radial | A positive angle of about 30 degrees ran clockwise in Camera Raw. Lightroom saved Feather 45 to 67 and retained the angle. Edge position and softness are approximate. |
| Ordered geometry | Camera Raw saved intersection as inverted subtraction. FastBridge imported an Adobe intersection, addition and subtraction in order. Both Adobe apps displayed all four parts of the FastBridge example. Use active linear and radial components only. Compare feathered overlaps visually. |
| Brush | Both apps recognized a single 12-point stroke. Camera Raw showed native brush controls and saved a change from +1 to -1 EV. The later multi-stroke test below extends this initial result. |
| Colour Range | Camera Raw generated the orange sample. Refine 25 and 50 corresponded to 0.242424 and 0.494949. FastBridge kept the original sample, wrote 0.747475 and adjusted exposure. Lightroom displayed Refine 75 and -0.60 EV. Single-point selection rendering uses approximate source sampling. Creating a fresh Adobe colour model and moving the original sample are outside this subset. |

For local regression set FASTBRIDGE_MASK_LAB to the folder with Verify.NEF and ZCombo.NEF and FASTBRIDGE_MASK_RETURN to the folder with the saved Canon.CR2 and Generated.NEF pairs. Run the tests desktop_mask_exchange and adobe_returned_three_masks. Leave FASTBRIDGE_MASK_LAB_OUT unset for read-only checks.

## Paint, erase, range and colour exchange on 24 December 2026

On a Nikon D40X NEF test copy, Camera Raw 19.1 saved a three-part paint aggregate. The two positive strokes had MaskValue 1 and the eraser had MaskValue 0. All three used MaskBlendMode 0. The eraser used CenterWeight 1. FastBridge now supports up to 15 embedded strokes with 64 total points in the supported constant-parameter syntax. It retains the exact original paint XML when only a local adjustment changes. Pressure changes, external tables and some additional brush styles stay protected. Changing the stroke count of a linked brush requires a separate copy.

FastBridge produced fresh **Bright tones** and **Paint and erase** masks from the Rust exporter. Both Adobe editors showed luminance transitions at 40/60 and 90/100 with exposure -0.80 EV and a brush exposure of +1.20 EV. Lightroom showed the luminance overlay over the sky and lit facade. After changing brush exposure in Lightroom and saving metadata, the XMP contained LocalExposure2012 -0.27125 and all three paint entries. FastBridge reimported the Lightroom brush change, adjusted the lower luminance transition to 30/60, and Camera Raw displayed 30/60 and 90/100. Dragging a range handle in Adobe did not establish a saved geometry change. This test confirms editable parameters and structure. A pixel-level comparison of brush opacity, feather falloff and luminance mapping remains open.

The same global test used +0.75 EV, blue saturation -25, midtone hue 230 and saturation 35, and a raised blue curve. Camera Raw retained those values on save. The initial incomplete custom white balance yielded 5500 K and +10. An explicit pair of 5209 K and 0 survived Lightroom. Camera Raw also displayed that pair directly from the corrected exporter. The exporter now writes whole kelvin and includes a tint on fresh custom packets. Existing non-DNG tint is preserved when uncalibrated. White balance remains camera dependent.

**Colour Range limitation.** Lightroom crashed during an isolated experiment with two manually combined PointModels entries. The cause was not isolated. The original Adobe test packet was restored. FastBridge does not author this structure. Keep multiple samples and new colour selections in FastBridge. An existing single Adobe sample can still be refined. Preview sampling uses a small neighbourhood of similar colours to reduce isolated pixel noise.

The read-only ACR tool checks exact identifiers and flags ambiguity. The real sample resources matched patch references only. No binary selection rendering or AI processing is enabled.

Set FASTBRIDGE_FOURTH_LAB to the local folder containing the EraseArea and Lightroom NEF/XMP pairs to enable desktop_fourth_exchange and lightroom_fourth_return in the Rust suite. Keep the optional output paths unset to avoid writing test packets.

## Local regression coverage

The December 2026 regression ran 49 Develop migration tests with FASTBRIDGE_ADOBE_MASK_READBACK and FASTBRIDGE_FOURTH_LAB set to the Adobe-returned fixture folders above, and FASTBRIDGE_XMP_READBACK set to a separate folder containing FastBridge-written XMP alongside CR2 and DNG test photos. It exercised the saved Lightroom and Camera Raw mask changes, re-export, stale FastBridge payload detection and native recipe readback. Six browser XMP tests also passed, covering rating, labels, keywords, nested descriptions and the keyword limit. The fixture-gated tests return early when their environment variables are unset; a passing default run alone does not establish that the real-photo fixtures ran. These checks cover metadata and the specific cases described here, not pixel-level agreement, all cameras, all Adobe versions or all mask types. They do not replace the visual comparisons and limitations above.

A later full offline run passed 762 tests, with 29 ignored, using `FASTBRIDGE_ADOBE_MASK_READBACK=references/FBMaskTest01` and `FASTBRIDGE_FOURTH_LAB=references/XmpFourth` (paths relative to the workspace containing the repository). `FASTBRIDGE_XMP_READBACK` was unset in that run, so its native real-photo readback test returned early. The Adobe-returned EraseArea packet contains a stale FastBridge recipe; the regression checks that saving over it is refused, then tests Adobe mask preservation on an in-memory copy with that recipe attribute removed. It does not modify the fixture.

## Working safely

Use File Info and explicitly select **Also write saved Develop settings** to share a saved master. Review the projected masks first. When another application changes the XMP, use the Adobe Migration Report and review **New copies** to keep an existing FastBridge master intact. A virtual copy does not automatically replace the master sent to XMP. Lightroom Classic stores edits in its catalog. Before reading external metadata into an existing catalog entry, protect any catalog-only edits. See [Adobe metadata actions](https://helpx.adobe.com/lightroom-classic/desktop/organize-photos-in-lightroom-classic/advanced-metadata-actions.html).

Further references include the [Adobe XMP specifications](https://developer.adobe.com/xmp/docs/xmp-specifications/), [Adobe sidecar storage](https://helpx.adobe.com/lightroom-classic/desktop/organize-photos-in-lightroom-classic/create-xmp-acr-files.html) and [independent mask observations](https://github.com/LrGenius/LrGeniusAI/wiki/Dev-AI-Edit-XMP-Findings). Treat subtype mappings and binary encodings as provisional until verified with controlled files.
