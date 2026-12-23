# FastBridge editing guide

## Moving around a zoomed photo

In Develop, hold **Space** and drag to pan with any tool selected. Release to keep editing. Middle-drag also pans. On a touchscreen use two fingers to move the photo and pinch to zoom. A single finger still paints with the active tool. Drag the bottom or right scrollbar to move along one axis.

After a Heal, Clone or Patch stroke, drag inside the blue source circle to choose another sample. The yellow target stays fixed. Alt-click on Windows or Linux, or Option-click on macOS, to put the selected source at a specific spot. Keep pins visible to grab the circle.

Use a copy of the catalog when testing. Earlier builds cannot open all newer masks. Original photos stay unchanged.

## v14

Select **Masking** and choose **+ Mask**. Try Fine, Soft, Hard or Wash. Right-click on the image while drawing to open the brush palette. Size controls the next stroke. Flow and feather apply to the component. Use Alt or the Erase control for corrections. Enable Contact loupe to inspect the source while holding the pointer down.

**Sample** records starting colour on new strokes. **Connected** follows similar neighbours within each stroke, including erase strokes. **Wand** selects from a click. Enable Include disconnected colors to search the whole frame. Tune Tolerance, Smooth, Feather and Expand / contract. Inspect with Edges and use Add or Subtract for manual corrections.

The connected field uses an image-relative grid up to 640 pixels along its longest side, restricted to the stroke bounds for brushes. Refinement units refer to that grid. Very fine boundaries can disappear. The result is resampled in source space for every output tile. Superseded browser jobs can cancel during selection. The editor overlay still computes synchronously.

The brush hierarchy, overlay and brush controls were reviewed on the Nikon D40X sample in Camera Raw 19.1 from Bridge. The quick palette takes inspiration from [Krita](https://docs.krita.org/en/reference_manual/popup-palette.html).

## v15

Select the main row of a mask. **Local effects and detail** controls texture, clarity, dehaze, sharpness and noise reduction. **Local curve** has nine draggable points. Double-click a point to reset it. Use the master Curve panel for RGB or individual channels, independent resets, numeric output and targeted dragging on the photo.

Enable **Linear exposure and white balance** to apply those changes before tone mapping with the CPU reference renderer. It evaluates coverage from source colours. Existing display-based masks retain their original rendering by default. Local detail reads nearby source pixels without writing outside the selection.

The optional histogram samples the visible masked area while drawing with the overlay enabled. **Show source clipping** marks black in blue and any clipped channel in red. These are decoded source values, separate from the final image histogram.

## v16

Choose **Foreground** and drag a box around the subject. Start with the subject near the middle. Switch to **Keep** to mark a feature in green (+) or **Remove** to exclude it in orange (-). Hold Alt or Option while starting a Keep stroke to remove instead. A mark can include a separate feature outside the box.

Return to **Box** to drag a corner or draw a replacement box. Both actions preserve your marks. **Undo mark** removes the most recent stroke. **Clear marks** resets the selection to the current box. Each component holds up to 14 marks. Use **Hide guides** to inspect coverage without the outline and strokes. Invert for the background. Use another mark when similar colours meet, or when the selection is nearly empty. **Sky** selects a connected region from a click or top seed. Use Subtract for unwanted reflections. **Magnetic lasso** attracts your traced path to nearby contrast and closes it on release.

For brickwork, foliage and other repeating detail, try **Textured surface**. It reduces the influence of individual edges in busy areas. With both Keep and Remove marks, it also compares colour and local contrast to your marks. If a box includes two different backgrounds, mark each one. For example, when selecting a tree against a sky and crowd, place Remove strokes on both the sky and the crowd. Toggle the option off to compare the original outline without losing your marks. It is saved per mask and defaults to off.

The foreground tool uses a seeded watershed at up to 384 pixels and source-colour weighting along uncertain boundaries. The test suite compares the flood with an exhaustive minimum cut on a tiny separated target. This checks a simple case only. The tool does not recognize objects. Inspect hair, trees, overcast skies and reflections manually. Sky selection uses colour, brightness and connectivity with no sky classifier.

## v17

Select **Eye Assist** and click inside an iris. Inspect the proposed centre and axis ratio. Drag a fresh radius or move the centre, angle and axis pins manually. Upper and lower lid controls trim the mask. Catchlights are protected by default. Red-eye correction starts at zero. Add an Eye Assist component to share one adjustment across both eyes.

**Portrait** starts with a drag between eye anchors or a manual oval. Use Sample on the cheek to restrict the result by colour. Eye and lip exclusions use approximate geometry. Subtract a brush for glasses, stray hair or corrections. Find pair is experimental and searches only inside a user-drawn box. Check every suggestion. There is no background search, trained model or face identification.

Testing includes synthetic irises, blank images and a [public NASA portrait from scikit-image](https://scikit-image.org/docs/stable/api/skimage.data.html#skimage.data.astronaut). These samples do not establish reliability for profiles, closed eyes, glasses, all lighting or a representative range of ages and skin tones.

## v18

In **Light**, enable **Show clipped RGB channels** to inspect output clipping. White means all three channels clip. With **Recover RAW highlights** enabled, the CPU renderer estimates missing channel values from nearby consistent colours, then applies a shared highlight shoulder. A soft shoulder can make clipping indicators disappear even where no detail remains. Fully saturated areas have no recoverable texture.

**Detail** includes the 1.8 processing switch. New edits get stronger shadow noise control and limits on sharpening halos. Older recipes retain their processing until you opt in. This switch affects both detail and highlight recovery and travels with either group during synchronization. The tone table now borrows the recipe throughout generation.

Choose the loupe and enable **100% Before | After**. The left half preserves crop, rotation and lens geometry on the same decoded source. The right half includes the adjustments. Set the default in Camera Raw preferences. Under repair tools, move between used spots, nudge the source and adjust dust sensitivity. Dust visualization finds local dark dips and can also flag real texture.

### Rendering checks

The local seven_family_sheet test compares 640-pixel CPU renders from the same neutral decode. Adjustments use +0.35 EV, shadows +18, highlights −24, colour noise 45, luminance noise 20 and sharpening 42. The counts below are individual channels at 65535 after rendering. They isolate downstream processing from changes in RAW decoding.

| Sample | Neutral | Adjusted legacy | Adjusted 1.8 |
|---|---:|---:|---:|
| Canon 350D | 5780 | 2959 | 129 |
| Nikon D40X | 734 | 617 | 29 |
| Olympus E-P3 | 159 | 224 | 15 |
| Pentax K-7 DNG | 0 | 0 | 0 |
| Sony ILCE-7SM2 | 0 | 203 | 131 |
| Fujifilm RAF | 3393 | 919 | 6 |
| Sigma X3F | 0 | 0 | 0 |

Visual review of the contact sheet showed softer bright water reflections and small changes to bright sky. The dark Sigma image remained dark. These thumbnails cannot establish fine-detail quality. The five pinned samples and two local extra fixtures are required for all seven rows.

The digital 216-patch sRGB chart had maximum channel error 1 in 65535 on Windows x64. Synthetic warm, cool, neutral and bright ramps matched their native crops exactly. These checks cover arithmetic only. Physical chart captures, mixed-light portraits, tungsten and backlit field tests across all cameras remain open. The linear Display P3 floating-point patch experiment preserved extended values through a matrix round trip. The shipped renderer still uses 16-bit decoded RGB with transient floating-point processing and sRGB output.

## v181

**Find an adjustment** with Ctrl+F in the editor. Search by effect, including iris, denoise, WB or tone curve. Enter opens the first matching panel. Hidden panels can be discovered this way. Changed filters by differences from defaults, so a legacy processing setting may also appear. The open panel stays available while resetting controls. Click × to clear both filters.

**Inspect the image** using RGB, R, G, B and Y above the panels. The channel views are grayscale. Shift+F toggles Focus. Green marks strong fine contrast on the current render. Inspect the native view or loupe at 100% and adjust sensitivity to avoid mistaking noise for focus. Preferences → Camera Raw sets the starting sensitivity. Previews never enter the saved recipe or export.

**Cull with the keyboard** by enabling Advance after keyboard rating or reject in Label or thumbnail preferences. Use 0–5 or X. Advance is off by default, ignores key repeats, stops at the last photo and leaves multiple selections alone. Mouse clicks and menu ratings keep their existing behavior.

The panel finder draws on [darktable module search and grouping](https://docs.darktable.org/usermanual/5.6/en/darkroom/organization/overview/). Channel inspection and focus peaking draw on [RawTherapee preview modes](https://rawpedia.pixls.us/preview_modes/). The implementation uses local contrast and no trained models.
