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

Enable **Use pen pressure for brushes** in Camera Raw preferences or toggle pressure in the brush controls. Initial pressure determines each stroke’s size where the platform supplies a positive touch force. Pressure does not vary width continuously during a stroke. Mouse and devices without reported force use the ordinary brush size. In an open mask with Expand / contract available, use Up and Down to change that value outside text input.

## Verification

Run the following release tests individually from a configured build environment.

```text
cargo test --release --locked smooth_iso_anchors
cargo test --release --locked preset_amount_keeps_baseline
cargo test --release --locked depth_range_and_roundtrip
cargo test --release --locked real_depth_plane -- --ignored --nocapture
```

The optional last test needs [pug.heic](https://github.com/bigcat88/pillow_heif/blob/master/tests/images/heif_other/pug.heic) and [pug_depth.png](https://github.com/bigcat88/pillow_heif/blob/master/tests/images/non_heif/pug_depth.png) in the local target directory for its pixel comparison. It returns early without the HEIC. On Windows x64 the 768 × 576 decoded depth plane matched all 442,368 reference samples exactly before normalization. One fixture does not establish support across all phones. Pen hardware and additional device orientations still require field tests.
