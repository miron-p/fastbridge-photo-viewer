# FastBridge 1.9 · Versions and reference edits

## L1 · Keep different edits of one photograph

Open the editor and select **Versions**. Enter a new name such as Evening and click **Save now**. This immediately saves a snapshot of the adjustments, including crop and masks. It does not duplicate the original file. Cancel in the main editor leaves named versions in place.

- **Edit copy** opens an independent editing session for that version. Choose **Save version** to replace that named edit and return to the master, or **Cancel** to discard changes to the version. The filmstrip is unavailable during this session.
- Clicking the **version name** recalls its settings into the working edit. This is how to use a version as the starting point for a new master. Use Undo before Done to revert.
- **Export…** opens Save Options for just the named edit. Check the destination, resolution, naming and metadata as usual. The suggested document name includes the version. A different naming scheme can override that suggestion. No need to recall the edit first.
- To duplicate or rename, type an unused name and choose **More → Duplicate** or **More → Rename** on the source row. **More → Remove…** asks for confirmation. Names are limited to 64 characters. Each photograph can have up to 32 named versions.

**Copy and paste between versions.** Right-click a version name or open **More** and choose **Copy Develop Settings**. Right-click the destination version, choose **Paste Develop Settings…** and review the selected adjustments before applying. This updates only the destination version. The working edit and master remain unchanged. The previous recipe stays as a named *Before paste* backup. If all 32 slots are full, paste is blocked until a slot is freed. Use the backup as a new independent version, or rename it after removing the unwanted destination. A proof version keeps its printer settings when pasting edits.

Named edits are held locally. To take them to another installation, choose **Save bundle…**, select a new JSON filename and copy that file with the original. Open the photo there and choose **Versions → Import bundle…**. This is explicit and independent of XMP. It adds all names or none. Resolve duplicate names before importing. A bundle stores named edits only, so save any working edit you want to carry as a named version first. The size limit is 8 MiB. A sampled content check helps detect mismatched photos but does not verify every byte. Keep the correct companion with each original. No existing companion is overwritten.

## L3 · Keep a reference visible across a shoot

On a reference photograph, select the normal RGB preview, turn off both clipping indicators and wait for the full preview. In **Versions**, choose **Pin current preview as reference**. Select the next photograph in the filmstrip. The left pane retains the frozen preview. Use **Fit**, the zoom slider and the scroll area to examine it independently. Click **Unpin** to release it.

The reference uses the settled preview resolution. Magnification enlarges those pixels. It does not load a second full-resolution RAW. The reference does not follow further edits. A change indicator compares the pinned recipe with the active image or an available filmstrip draft. External changes are not monitored. Pinning does not change the selection for sync. The reference uses monitor correction without a printer simulation.

## S4 · Match a patch across photographs

1. On a reference frame select **Edit → Color → Sampler**. Pin a flat midtone, for example a grey card in the same light as the subject. Choose **Set brightness target** beneath the pin.
2. Select another frame in the filmstrip. Reopen **Color → Sampler** and pin the same surface. Check that the crop and lighting are appropriate. The photographer chooses each point.
3. Choose **Match exposure**. This adjusts global exposure and enables the highlight warning. Inspect bright areas and use **Ctrl+Z** to undo the exposure change. **Forget** clears the target. Closing the editor also clears it.

The fitter uses median linearized sRGB luminance over an 11 × 11 native neighbourhood, separate from the single-pixel RGB and Lab readouts. It rejects clipped, dark, very bright or uneven samples and tries exposure changes up to two stops in either direction within the slider range. It renders small crops to account for the actual tone response. It declines a result more than 0.1 stop from the requested patch brightness. Use consistent camera settings and profiles. A matching patch does not guarantee matching colour or lighting elsewhere. The operation does not set white balance.

## L8 · Prepare a print variant

Choose **Proof → Select printer ICC…** and select the intended paper profile, rendering intent and desired proof options. In **Versions**, enter a new name and choose **Make proof version**. Use **Edit copy** to adjust the print rendition independently of the master. The profile must match the saved fingerprint. On another machine select the same ICC file in Proof first. The bundle records the profile identity and settings without embedding the ICC or opening an arbitrary profile path.

Proof versions start export with **Print TIFF**. Soft proofing, paper simulation and gamut warnings affect preview only. Check output colour space and printer management separately. The preview simulation is never baked into the exported pixels.

## L9 · Change the Before reference

In **Versions**, choose **Set current as Before** before making the next change, **Before** beside a named edit, or the corresponding **Set … as Before** for a history step or saved version. Press **P** to toggle Before and After. **Reset Before** restores the original baseline. The baseline is temporary and independent of the working edit.

The split loupe and Compare workspace use the selected baseline with the active framing, lens geometry and decoded source to align pixels. In Compare, selecting a numbered saved version overrides that baseline for the comparison. A full Before toggle can show different framing. Use separate previews when assessing changes that require different RAW decodes.
