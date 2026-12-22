# Camera defaults, preset amount and depth masks

## Smooth ISO detail defaults · L4

Open **Camera defaults and lens profiles → Smooth ISO detail defaults**. On a low-ISO photo, adjust Detail and set an anchor. Repeat at a higher ISO for the same camera. Select a specific body for both anchors if you want to use its serial number. Setting an existing anchor replaces that point. Delete an anchor with **Delete rule**.

A matching pair for the specific body takes priority over model-wide anchors. The nearest two anchors interpolate luminance noise reduction, colour noise reduction, sharpening amount and masking in exposure stops. ISO 400 is halfway between 100 and 1600. Outside the anchor range, the nearest endpoint applies. Missing ISO or fewer than two matching anchors leave the ordinary camera defaults intact.

Anchors override only those four values in new edits. Existing saved edits remain unchanged. **Preview interpolated detail** explicitly applies the four settings to the current working edit.

## Preset amount · L5

In **Adjustment presets**, set Amount before choosing a preset. At 0% the edit stays unchanged. At 100% the normal preset applies. Intermediate amounts interpolate numeric Light, Color, Detail and manual lens controls from the edit at the moment of application. Curves, mixer, effects, calibration, profiles and processing switches retain their current values at partial strength. Each click starts a new application. Undo before trying a different strength against the same starting edit.

Named adjustment presets exclude local masks, embedded depth and repair paths. Applying one preserves the destination photo’s own local work.

## Embedded depth · L10

On a compatible HEIC or HEIF, open Masking and select a fresh component. Choose **Read embedded depth** and inspect the grayscale preview. **Use depth on selected component** replaces its previous selection shape. Click a point on the photo or set **Map value**, then adjust **Range**, **Feather** and inversion. Use Add, Subtract or Intersect to refine the result.

The values are relative to the embedded plane. Bright areas indicate larger encoded values. Camera conventions vary, so check which end represents nearby objects. This feature does not estimate distance or create missing depth. The capture device determines how its original depth plane was produced.

The reader accepts a single MPEG HEVC auxiliary depth plane linked to the primary image, identified by `urn:mpeg:hevc:2015:auxid:2`. It validates the item relationship and decodes that item with its own transforms in a private memory buffer. The original file stays unchanged. Input is limited to 64 MiB with a monochrome depth plane of up to 4 MP, at most 4.5 MP coded. Unsupported alpha combinations, missing associations, nearly uniform maps and display aspect ratios differing by more than 2% are rejected. Aspect ratio cannot guarantee pixel alignment. Inspect registration before applying.

Reading starts on demand. A normalized 8-bit plane up to 256 pixels on its longest edge travels with the edit. Fine boundaries may need brush correction. No depth analysis runs on folder open. Do not copy a depth selection between files. Deselect Masks in Sync and Paste when the source includes depth.

## Drawing

While dragging a brush or gradient, release to finish or press **Esc** to restore the previous mask. Done and Export wait for you to finish. Press **Enter** or **Ctrl+S** after release to save or open the export dialog. A shortcut pressed during the drag does not run later.

Enable **Use pen pressure for brushes** in Camera Raw preferences or toggle pressure in the brush controls. With this option on, positive force samples vary the width of the brush or eraser along the stroke. The selected size is the maximum. Light pressure narrows the tip. Mouse input and devices without reported force use the ordinary brush size. This setting is off by default. Existing constant-width strokes retain their original appearance. Use this build or newer to reopen variable-width masks because older builds reject the new width markers. In an open mask with Expand / contract available, use Up and Down to change that value outside text input.

Release the brush or gradient to commit one Undo step. Page Up or Page Down pressed at release waits for that last position. A detached Develop window following Browse also waits for the gesture to finish. Closing Develop while drawing cancels the unfinished stroke before offering the save choices. Earlier edits and history remain available if you choose **Keep editing**.

### Gradients near an edge

In **Develop → Masking**, choose **Linear** or **Radial** and drag on the photo or in its grey margin. Choose **Redraw gradient** to start again while keeping the local adjustments.

| Handle | Linear | Radial |
|---|---|---|
| White circles | Adjust the start and end of the fade | Move the centre or drag the outer circle to change radius and rotation |
| Blue square | Move the whole gradient | Adjust the axis ratio |
| Green diamond | Rotate around the midpoint | Change feather |

Hover for the handle name. The angle, axis ratio or feather value follows the active adjustment during a drag. When zoom or cropping puts a handle beyond the canvas, a line connects its visible control to the underlying geometry. The mask stays in place until you drag. Press **Esc** during a drag to restore the previous shape and keep Redo available. Releasing a changed gradient makes one Undo step.

## Verification

For a compact visual check, use a temporary working directory with a writable `target` subdirectory. Set `GRAINSTRIDE_DATA_HOME` and `GRAINSTRIDE_CACHE_HOME` to an isolated profile, `GRAINSTRIDE_SMALL_TEST=1` and `GRAINSTRIDE_RAW_TEST=corner-linear` or `corner-radial`. Run `fastbridge --smoke` on a folder containing a copy of the Nikon D40X sample. Inspect the four controls at the top right of the photo in `target/editor.png`. No physical touch input is generated.

Run the following release tests individually from a configured build environment.

```text
cargo test --release --locked smooth_iso_anchors
cargo test --release --locked preset_amount_keeps_baseline
cargo test --release --locked depth_range_and_roundtrip
cargo test --release --locked real_depth_plane -- --ignored --nocapture
```

The optional last test needs [pug.heic](https://github.com/bigcat88/pillow_heif/blob/master/tests/images/heif_other/pug.heic) and [pug_depth.png](https://github.com/bigcat88/pillow_heif/blob/master/tests/images/non_heif/pug_depth.png) in the local target directory for its pixel comparison. It returns early without the HEIC. On Windows x64 the 768 × 576 decoded depth plane matched all 442,368 reference samples exactly before normalization. One fixture does not establish support across all phones. Pen hardware and additional device orientations still require field tests.
