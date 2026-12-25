# FastBridge working checklist

This list supplements [the 2.0 plan](PLAN-2.0.md). A checked item describes the specific work completed. Hardware and visual comparisons have their own acceptance checks.

## Release order and working method

See the [reference audit and capture checklist](UI-REFERENCE-AUDIT-1.9.5.md) for matched baselines, evidence gaps and success criteria.
See also [1.9.5 capture observations](UI-CAPTURES-1.9.5.md) for the matched Browse, Develop and mask states.

**1.9.6 — UI**

Implementation in progress: Browse has direct thumbnail ratings, an inline rating filter, explicit empty-filter feedback and a Folder / Working Set filmstrip switch. Import has background destination checks and a destination link. Deliver displays the destination and review controls together; completed jobs have a compact row. Crop double-click handling is implemented.

Native acceptance still needed: compare these layouts against the saved captures; exercise star hit targets, filter combinations, filmstrip ordering and W; verify import duplicate checks and cancellation with real files and devices; test Deliver dry runs and failures; and verify crop gestures with mouse, pen and touch.

- [ ] Replace the existing quick-rating UI with the compact inline control in the Lightroom capture: flag icons, a ≥ / = / ≤ dropdown and five clickable stars immediately above Working Set. Keep the full shared filters available.
- [ ] Make zero-result filters explicit and ensure comparator choices are discoverable without obscuring rating choices; compare the captured Lightroom and FastBridge states.
- [ ] Let users click a star or empty dot beneath a Browse thumbnail to set that photo’s 1–5 star rating directly. Reduce wasted vertical space and padding while keeping stars readable and easy to click or tap; preserve the colour band and do not open the photo.
- [ ] Polish the folder tree hierarchy, icons, tabs and favorites, including hidden-folder handling.
- [ ] In Crop, double-clicking inside the crop commits once and exits. Do not commit from handles, a drag or outside the crop.
- [ ] Evaluate one strip in Filmstrip view, with a Folder / Working Set switch, instead of two filmstrips. Preserve W, ordering and selection; keep this as a proposal until evaluated.
- [ ] Simplify crowded Develop panels through progressive disclosure without hiding active edits.
  - Implemented: secondary white balance, detail processing and crop-edge controls have disclosures; Effects and grading use full-width tracks, and edited Effects options are marked. Curve, Mixer and History already use compact selectors or direct rows. Preset and sync guidance remains available in tooltips.
  - Still to verify: active-option visibility after reopening and switching photos, narrow and high-DPI layouts, mouse/touch/keyboard interaction, and comparison against the saved Camera Raw and Lightroom captures.
- [ ] Review mask group and component selection, overlay, Add, Subtract and Intersect controls against the captured Lightroom states; validate behavior and saved masks separately.
- [ ] Make repair source and destination distinguishable. FastBridge's native Heal source move at 100% kept the target fixed and Refresh returned the source; verify persistence and undo. The Camera Raw drag captures do not show moved endpoints.
- [ ] Surface identical destination duplicates as soon as the import destination is selected; keep sources untouched, provide a destination link and compact progress without pushing navigation down. Verify cancellation, error recovery and camera import.
- [ ] Make the full Deliver destination and dry-run option easy to find; compare an actual FastBridge export and its failure and recovery states with the captured Bridge export.
- [ ] Touch currently works as expected, according to the user. Retain touch regression coverage.

**1.9.7 — Image quality**

- [ ] Make substantial image-quality improvements, including investigating the Nikon RAW alignment and image-bound differences before claiming Adobe geometry parity.

After UI and image quality, assess HDR; then complete performance and release testing before 2.0. Work in small scoped batches, use targeted tests and existing fixtures, avoid repeated broad reviews, and run the full suite at each milestone.

## Next Browse review

- [ ] Plan and review the **Working Set** filmstrip alongside Collections. Gather across folders, carry the ordered set through all four modules, choose a subset or the whole set for output and optionally save as a collection. See [the interaction plan](../FastBridge-1.9.3/WORKING-SET.md).
- [x] Automated input checks verify W toggles the displayed full-screen photo, focused carousel photo or Browse selection. Mixed selections add missing photos only. Fully included selections remove together. Test Undo and key repeats.
- [ ] Verify a small persistent membership checkmark in full screen, on each carousel card and on Browse thumbnails. Check immediate updates, count, zoom, loupe and focus.

## XMP interoperability

- [x] Import standalone version 4 luminance selections approximately. Preserve Adobe's original range data when writing back supported local adjustments.
- [x] Describe mixed mask components and unavailable Adobe selections in the migration report. Check for an ACR companion without reading its contents.
- [x] Add explicit, bounded TIFF resource extraction to the read-only ACR diagnostic.
- [x] Stage and verify Browse copies and roll back the current photo family on a recoverable failure. Keep completed families and conflicting files.
- [ ] Compare luminance overlays on an upright RAW at multiple exposure levels in both Adobe apps. Verify a handle change saved from Adobe and compare the resulting overlays.
- [x] Test rotated ellipses, ordered gradient groups, imported single-point Color Range and one embedded paint stroke on real Adobe desktop apps. See [the compatibility matrix](MASK-XMP-INTEROP.md).
- [x] Test embedded multi-stroke paint and erasure, standalone luminance creation, global colour and curve exchange, and per-file compatibility warnings in the XMP review.
- [x] Detect duplicate or ambiguous ACR identifiers in the read-only inspector.
- [ ] Compare Adobe and FastBridge renders quantitatively for feathered and overlapping masks. Verify pressure and larger brush sequences.
- [ ] Collect a genuine multi-point Colour Range from an isolated Adobe test catalogue before attempting native creation. Investigate verified single-channel ACR resources.

- [ ] Desktop validation pending: check Metadata defaults and persistence, D / Ctrl+R first-encounter notice and queued report, File Info Ctrl+Alt+Shift+I explicit write review, RAW naming conflicts, DNG Adobe sidecar configuration, JPEG/TIFF private sidecars and native recipe round trips. Compare representative Adobe renders and confirm `.acr` files remain untouched. See [XMP settings and writing back](MIGRATION-1.0.md#xmp-settings-and-writing-back).

## 1. Develop and import

- [x] Support hand panning, touch and scrollbars. Move the repair source with the destination fixed.
- [x] Add Highlights, Lights, Darks and Shadows with dividers and a shaded adjustment envelope. Keep individual channel curves.
- [x] Use the press position to select the tone and final release to finish a drag. Exercise quick and multi-frame gestures in RGB, individual channels, Regions and Color Mixer.
- [x] Sample a small neighbourhood for curve and colour tools. Preserve Point Color adjustments on resampling. Separate Reset adjustments from Clear sample.
- [x] Offer import for a new Windows portable device or a removable DCIM card while browsing. Include the preference in Import.
- [x] Add optional machine-wide Windows AutoPlay installer, first-connection offer and Windows settings shortcut. No automatic copy or cleanup.
- [ ] Verify on the ASUS and Surface with touch, pen and a mouse. Check active masks, clone and pan, fast picker drags, undo, reopened recipes and exported pixels.
- [ ] Test the optional installer in a clean Windows profile. Attach the Nikon Z f and an SD reader separately with FastBridge closed and open. Check registration, first prompt, chosen defaults, duplicate windows, cancellation, reconnect and uninstall. Test the previous per-user install separately.
- [ ] Verify a large background camera import with backup, disconnect, reconnect and missing named workflow. Confirm originals remain on the device.
- [ ] Check first connection while another editor or modal is active and cameras that enumerate slowly. Test simultaneous device arrivals.

## 2. Remaining interface and editing comparisons

- [x] Add eight independent Point Color samples, resampling, removal, selection preview and Alt/Option hue isolation. Keep the compact edit record under 256 bytes.
- [x] Check Bridge and Lightroom status bars, add Browse quality choices, batch visible thumbnail reads and retain recently decoded RAW sources with limits. See [test procedure and timings](POINT-COLOR-AND-PREVIEWS.md).
- [ ] Measure cold and warm first-screen latency in the problem folders, including HEIC, then compare actual Develop reopen time and working set against Camera Raw after browsing under pressure.
- [ ] Verify multiple simultaneous camera arrivals, metadata field choices and scheduling across independent Workflow jobs. Custom and foreign XMP label sidecar round trips have headless coverage; also check them in the desktop workflow. Label choices now omit overridden and duplicate names and distinguish a literal “(none)” label from no label.

- [x] Inspect Lightroom and Camera Raw colour layouts. Test maximum Blending and Balance, wheel orientation, modifiers, Global controls and shared Split Toning settings.
- [ ] Compare Point Color, HSL, three-way grading, global wheel and Split Toning on skin and saturated fabrics. Check visual range feedback, neutral colours, reset and bypass.
- [ ] Compare Detail and sharpening masks across all three applications. Use a genuine purple and green optical fringe for Defringe.
- [ ] Compare profile handling, calibration, distortion, perspective and Guided Upright. Check horizon placement and edge cropping.
- [ ] Compare grain, vignette and non-AI lens blur with manual depth. Verify bokeh, transition edges and export consistency.
- [x] Add an explicit vignette processing flag: older recipes retain their previous response, while new edits apply Highlights to darkening only. History, transfers, reopening and a Nikon RAW render have automated coverage.
- [ ] Compare vignette styles and rendered pixels with Adobe on representative photographs; the processing change alone does not establish parity.
- [ ] Revisit repair mode changes, source selection, range mask refinement and skin texture. Compare snapshot creation, history, templates and before/after with virtual copies.
- [x] Review all 19 Bridge preference pages and map the controls to FastBridge. See [settings and colour review](PREFERENCES-AND-COLOUR.md).
- [ ] Test laptop readability at high DPI, keyboard navigation and compact controls in all four workspaces.

## 3. Qualification before release

- [ ] Exercise carousel and multiple native loupes with large selections, offline sources and degraded files.
- [ ] Test independent and linked windows on physical mixed-DPI displays, including unplug, focus, undo and close behaviour.
- [ ] Verify Develop to Workflow to Deliver handoff, mixed orientations, virtual copies, dry runs, interrupted writes and recovery.
- [ ] Measure HEIC previews, cold and cached browsing, frame latency, colour accuracy, export consistency and memory recovery after editing. Aim for 400 MB in normal Browse. Measure heavy work separately.
- [ ] Repeat upgrades and clean install checks for Windows x64 and ARM64 plus Linux x64 and ARM64. Complete the release evidence matrix in the plan.

## Current implementation and checks

- [x] Working Set keeps ordered master and named-copy picks; Develop opens copies by ID and recipe digest and preserves master drafts. Saved collections and the search scope chooser support cross-folder work. Visible Browse thumbnails can progressively upgrade. Device discovery groups arrivals and uses bounded 2, 4 and 8 second retries for slow enumeration.
- [ ] Verify these flows in a native window: mixed master/copy order and selection, dirty-copy blocking and cross-file draft recovery, saved collection reopen and search scope changes, and thumbnail upgrades while scrolling and changing tile size. The isolated catalog test covers copy identity, digest, rename, replacement and master preservation; headless Browser transition coverage remains incomplete. The marker-guarded native regression has not been run; physical acceptance remains outstanding.
- [ ] Test simultaneous cameras/cards and slow or failed enumeration on physical devices, including delayed arrivals, cancellation and reconnection. Measure cold/warm preview speed, scrolling and normal Browse memory against the 400 MB target.

- [x] Implement metadata field visibility preferences, a Working Set output picker, independently scheduled Workflow jobs, and custom XMP label round trips with effective label filtering including literal "(none)" versus unlabeled. The integrated offline release suite passed 683 tests with 28 ignored; targeted automated tests cover these changes.
- [ ] Accept these four workflows in the desktop app with real files and devices, including metadata display, output subset selection, job scheduling and XMP sidecar round trips.
