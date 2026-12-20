# Camera Raw controls and limits

## Colour and calibration

| Checklist | Where to use it | What to expect |
|---|---|---|
| P4 | Edit → Color → Auto WB | Samples up to 32,768 pixels, rejects clipped and strongly coloured candidates and uses the least saturated third for temperature and tint. If there are too few candidates, use the neutral picker. |
| P4 | Edit → Color → Calibrate white balance | See the estimated as-shot temperature and how it was derived. Enter a known reference if available, or choose Restore detected reference. The override changes the scale for this session without shifting the current image. Drag Kelvin to change the relative adjustment. Saving preserves that adjustment. |
| P5 | Edit → Color → Sampler | Place up to nine pins. Each shows native RGB and CIELAB (sRGB, D65) for the camera decode with geometry and optics, and for the current edit. Use × beside one pin or Clear pins for all. Pin changes persist immediately in the local catalog, independently of Done or Cancel. Changing the original's location, size or modification time starts a fresh set. Positions are relative to the output frame, so check pins after recropping. |
| C6 | Edit → Color → Camera calibration | Import a chart CSV, then select a named profile at the current white balance. The profile browser stores up to 64 profiles locally. Choose No chart correction to return to the camera decode. |
| C4 | Camera defaults and lens profiles | Choose **Local Lensfun 0.3.4** in Camera defaults and lens profiles to use the 55 vendor XML files installed with this project. For a different database choose **Database folder…**. Select the local Lensfun directory containing the vendor XML files, or use **Open XML…** for one file. Check the suggested calibration or filter by maker, name and distortion model. Enable distortion, chromatic aberration (CA) and vignette corrections independently. Apply to the open image or choose **Use this database and options for new edits**. |
| C1 | Preferences → Appearance → Display ICC → Automatic | Windows selects the display covering most of the main native window. Linux X11 checks the active RandR monitor at the window centre. Detached Preview, floating Preview and floating Loupe have independent display transforms and cached textures. A manual RGB profile overrides automatic selection for every window. |
| O6 | Editor → Proof | Select an RGB or CMYK printer ICC up to 16 MiB. The editor sends sRGB preview pixels through the selected relative colorimetric, perceptual or saturation transform. The return transform uses relative colorimetric intent. Estimate paper colour uses the profile's media white point when available. Magenta warns of a round-trip shift larger than ten levels in any 8-bit RGB channel. This is a gamut estimate. Proofing affects the editor preview and detail tile only. Exports, sample values and browser previews remain unproofed. |

### As-shot white balance

The editor reads the red, green and blue as-shot gains during the normal RAW decode. When **Camera WB table** appears for a non-DNG RAW, entering Kelvin changes the red-to-blue ratio and preserves manual tint. Selecting a preset sets both temperature and tint from the file’s camera multipliers. As Shot returns to the original camera gains. Manual calibration switches to the relative scale. The table changes how the controls interpret Kelvin. It does not change the rendering of a saved recipe.

The table must have at least two distinct temperatures, valid gains and a strictly increasing red-to-blue gain ratio that spans the as-shot value. FastBridge interpolates the logarithms of gain ratios between adjacent entries in reciprocal Kelvin. It divides the target gains by the gains already applied to the image. Increasing Kelvin therefore increases the red multiplier relative to blue. The ratio of their geometric mean to green sets tint independently of common exposure. This is approximate because the editor applies gains to decoded linear RGB and the camera reports sensor-channel gains. FastBridge disables presets outside the measured table or available slider range. It does not extrapolate extra calibration points.

The [LibRaw Olympus preset list](https://github.com/LibRaw/LibRaw/blob/0.22.3/src/tables/wblists.cpp#L179) identifies the 4000, 4500 and 6600 K entries in the twelve-point sequence as fluorescent lights. FastBridge excludes them from continuous interpolation and retains the measured 4000 K pair for the Fluorescent preset.

The bundled RAW check held the as-shot reference fixed and predicted each in-range interior table entry using only its two neighbours. Mean absolute red-to-blue gain error in stops fell from 0.339 to 0.007 for Canon EOS 350D (12 entries), 0.211 to 0.001 for Sony ILCE-7SM2 (3) and 0.182 to 0.033 for Olympus E-P3 (7). This checks interpolation against camera metadata. It does not establish accuracy on a physical colour chart or a match to Adobe rendering.

Without a usable table, FastBridge combines the as-shot gains, daylight multipliers and camera-to-RGB matrix to estimate correlated colour temperature from the resulting chromaticity. Files without a usable reference, including ordinary rendered JPEGs and fallback decodes without LibRaw metadata, start with an explicitly labelled 5500 K assumption.

For [supported dual-illuminant DNGs](MIGRATION-1.0.md#white-balance-and-exposure), the Color panel reads the matrix metadata once per editor session. **DNG matrix** shows estimated Kelvin and tint together. Enter a target between 2500 and 10000 K with tint between −80 and +80. Presets outside the available gain range are disabled. The two sliders below remain relative to As Shot. A manual reference or a balance outside the calibrated range uses the relative scale. Choose **Restore detected reference** to remove a manual override.

As Shot means zero additional correction on the camera-balanced decode. With a detected or manually entered reference, the temperature presets aim for daylight 5500 K, cloudy 6500 K, shade 7500 K, tungsten 2850 K or fluorescent 4000 K. The temperature slider bounds the available shift. Tint remains independently adjustable. The scale is approximate, particularly under mixed light or sources with a strong tint. Auto WB estimates a neutral colour from the photograph separately. No temperature estimate is needed while browsing.

### Measuring a chart

Use the same camera and rendering profile for all measurements. Start from a neutral, well-exposed rendering. Supply at least six independent colour patches at each of one or two light temperatures. Include a variety of colours. Use one CSV line per patch, in the order Kelvin, measured red, green, blue, target red, green, blue. The six channel values must be in the 0–255 sRGB range. Prefix comments with #. The CSV limit is 256 KiB. A single illustrative row follows.

```csv
5500,137,89,72,142,88,68
```

FastBridge fits a regularized 3×3 residual matrix in linear RGB. For two lights it interpolates the matrices in reciprocal Kelvin. Selecting a chart links the correction to the current photo’s white balance for this editing session. Changes to Kelvin, the neutral picker, Auto WB and the calibration reference update the correction before the undo step is recorded. CPU rendering handles a nonzero correction. Reopening a photo, applying another correction or restoring a different one through undo leaves the saved matrix fixed. Select a chart again to link it. The fixed correction travels with the Color sync group and camera defaults. The method does not detect patches automatically or load Adobe DCP files.

Automatic selection requires an EXIF lens model and focal length. FastBridge normalizes case, punctuation and optional manufacturer prefixes, rejects conflicting lens makers and known mount mismatches, and uses the camera crop factor to distinguish otherwise similar profiles. If several lenses still tie, choose one manually. Hover over a row to inspect the mounts, crop factor and available corrections. **Stop automatic corrections** disables lookup for future edits. Existing recipes retain their settings.

The editor caches one local Lensfun index. Use **Reload** after changing the XML files. Folder selection reads the files directly inside the selected directory, up to 512 XML files and 64 MiB total, with 4 MiB and 8,192 calibrations per file and 65,536 calibrations overall. The panel counts skipped files. No database is downloaded and no XML scan runs during ordinary browsing.

Lensfun corrections approximate rectilinear poly3, poly5 and ptlens distortion with the radial control, linear or poly3 transverse chromatic aberration with red and blue edge offsets, and PA shading with vignette compensation. The editor uses the nearest available focal length and a nearby aperture for shading. Check corners and crop factor before batch use. Profiles without supported distortion data, adapted mounts, focus-distance interpolation and exact per-pixel Lensfun projection remain unsupported.

### Monitor detection

On Windows the main view uses the native window handle. Other preview windows convert the centre of their viewport to physical pixels using the current per-window scale, including negative desktop coordinates. The active profile comes from the monitor device context. Automatic detection also checks the Windows profile file's modification time during periodic probes. If you replace a manually selected profile, switch to Automatic and select it again. On Linux, an asynchronous X11 query checks the indexed root property `_ICC_PROFILE_n` for secondary monitors, then falls back to `_ICC_PROFILE`. This depends on the system publishing ICC data in RandR monitor order. The first frame can appear before the query completes. No profile is written to the system.

Native Wayland, macOS and systems without a readable supported ICC profile use sRGB unless a profile is selected manually. Display profiles are limited to 4 MiB. When the active display profile changes, pinned and four-up comparisons, import inspection, tethered captures and merge previews refresh from their original sRGB pixels on the next draw. Thumbnails, framing previews and native detail tiles rebuild as needed. The editor reapplies soft proofing before display correction. Samples and exported files stay independent of the monitor. Bounded previews retain their source while open so that changing displays does not require rereading the card.

Tests cover signed physical coordinates at common DPI ratios and independent cached previews switching from sRGB to Display P3 and back. Physical multi-display switching and proof accuracy still require hardware verification.

## Editing and comparison

- **C2** Under Repair, choose Heal or Clone, enable Paint and Freehand, then drag over dust or a scratch. Yellow marks the destination and blue marks the source. Alt-drag or enable Move source to reposition the whole sample path. Choose **Edit source points** and drag a blue point to change the sampled texture along one part of the repair. The destination stays fixed. **Reset source shape** restores a parallel path at the current source start. Use Ctrl+Z to undo a drag. Six repair slots each retain a start and up to twelve additional points with simplification for long strokes. Heal uses the starting tone offset for a parallel path. For a reshaped path it interpolates local tone offsets between corresponding points.
- **C3** Masking has six named components. Use New for an independent adjustment. Add, Subtract and Intersect combine with the preceding adjustment. A brush intersected with a colour or luminance range uses two components. Previously saved four-component recipes load with two empty slots.
- **E3** Use Compare on the tool strip. Choose Divider, Side by side or Stacked, and select Original or a saved version. In paired views, scroll to zoom, drag either image to pan both, and double-click to fit. Views use previews up to 1440 pixels and the same current decode, geometry and optics.
- **E6** Panels → Editor workspaces saves named layouts for the editor panel list and tool strip. Use checkboxes and arrows to change visibility and order. The current arrangement persists automatically. Explicitly opening a hidden panel via a tool or Panels menu can temporarily reveal it. These layouts are independent of browser workspace presets.

## C9 · Photo Merge

Read [Photo Merge](MERGE-1.0.md) for HDR and panorama settings, resolution limits and temporary storage.

## Validation scope

Unit tests cover neutral balance, D65 Lab white, Kelvin conversion, chart fitting and interpolation, invalid chart data, combined Lensfun corrections, sRGB proof round-trip, mask compatibility, freehand path bounds, layout validity and linked pane dimensions. A real instrumented display, printer and chart comparison is still required for physical colour accuracy.

Merge tests exercise translated synthetic exposures, rejection of flat alignment targets, ghost weighting, clipped-pixel recovery weights, cylindrical projection, panorama edge cropping and overlap blending. The integration test decodes the bundled Canon EOS 350D RAW, generates three shifted bracket frames at −1, 0 and +1 EV and an overlapping crop in temporary storage, then merges them through the production path. It checks the 304×184 HDR crop, the 448×184 panorama, mean panorama channel error below 8/65535, pixel-exact TIFF round trips and refusal to overwrite either result. These are controlled derivatives of one real scene. Validate additional handheld brackets and real-world panoramas before relying on a particular alignment.

## Printer comparison

The RGB and CMYK proof test takes the Ghostscript a98 and default_cmyk ICC files from Ubuntu libgs-common 10.06.0~dfsg-3ubuntu1.2. Extract the package under target/icc, then run `python3 proof-reference.py` on Linux with LittleCMS 2 available. Run `cargo test --release printer_reference -- --ignored --nocapture` from the project directory on either platform. No external profiles ship in the application.

The test compares 729 patches, including saturated colours and neutrals. Each engine independently transforms sRGB into device values and back using 8-bit channels. On Windows the mean absolute difference was 0.064 levels per channel for RGB and 1.025 for CMYK. The largest differences were 2 and 17 levels respectively. The 95th percentile was 0 for RGB and 3 for CMYK. These profiles returned the same numbers across the three intents. Profiles with distinct intent tables may differ. The comparison excludes paper simulation and warnings. It does not predict measured colour on a particular paper.
