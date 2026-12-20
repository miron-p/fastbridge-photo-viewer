# FastBridge 1.9 · Editing across a shoot

## Copy once, paste to a selection

1. Right-click a photo with saved edits in the browser and choose **Copy editing settings**. To copy an unsaved edit, right-click the photo in Camera Raw with the normal pan tool active. For a virtual copy, open **Versions** and right-click its name or use **More → Copy Develop Settings**. Copying a version leaves the working photo alone.
2. Return to the browser. Ctrl-click individual targets or Shift-click a range. Right-click **one of the selected photos** and choose **Paste editing settings…**. The target count should match the selection. Right-clicking outside it changes the selection.
3. Choose individual groups or **Changed globals**. This compares groups against defaults. A checked group replaces the whole group, including its default-valued sliders. **All global** leaves geometry, masks, repairs and processing version out. Processing version includes camera calibration and profile switches, so avoid mixing bodies when selecting it.
4. To keep existing exposure differences, leave Light unchecked and add a relative EV adjustment. Additive controls run after replacements and stop at slider limits. Temperature is an offset in slider units. A preset, copied recipe or selected batch always works on the current master unless you explicitly target a named version.
5. Press **Review targets**. Inspect the skipped count, target list and optional previews. Use the arrows to step through changes. Global transfers start with changed rows included. Crop, mask or healing transfers start with **no** rows included. Check each result with **Preview result**, then tick **Include this photo**. These groups replace existing local work, with no tracking or recognition. Embedded depth stays with its original.
6. **Apply reviewed settings** saves the included changes in one local transaction. Use **Develop Settings → Undo last settings batch** to restore the previous target recipes, even after restarting. The receipt covers the most recent transfer across folders. Subsequent changes to target recipes block undo. It does not roll back exports, XMP, the editor source or separately saved drafts.

The in-app clipboard holds one recipe in memory until replaced or the app closes. Nothing is copied to the operating system clipboard. To paste straight into a named variant, right-click the destination in **Versions**. It gets a named backup and keeps the master unchanged. To paste to a working edit, right-click the canvas and review the settings, then use normal Undo or Done.

## Sync from Camera Raw

Open several selected photos, then open **Sync** on the active image. Choose **Current photo** or **Use copied settings** to freeze the clipboard as source. Review targets and use **Done**. The active photo and its drafts save normally. When a target already has an unsaved filmstrip draft, save the draft first and review again. Changing the selection, source or transfer fields requires a fresh review. Switching active photos starts a fresh plan. Clear the transfer fields if you want to save only your current edits.

## Review and shortcuts

- **View → Survey selection** opens 2–24 selected photos. Arrow keys move the highlight. Delete hides a candidate from Survey only. Backspace restores the last hidden photo. Pin protects one candidate. Escape cancels. **Select finalists** replaces the browser selection without deleting or rating photos.
- **View → Paint keywords** lets you drag over thumbnails. Choose Add or Remove. Commas separate keywords. Each gesture has one organizing undo. Done exits the tool. As with other organizing edits, publish metadata separately if needed.
- **View & adjust** in the editor provides a touch toggle and surround colours. Hold E, S or T and drag on the image for exposure, shadows or temperature. Hold Shift to fine-tune. D cycles normal, dim, black and neutral grey. Click the surround or press Escape to return. The image pixels are unchanged by dimming.
- Camera Raw preferences provide overlay colour and initial pen pressure. Check [detail and masking](DETAIL-1.9.md), [versions, references and exposure matching](VERSIONS-1.9.md) and [client galleries](GALLERIES-1.9.md) for the other workflows.

## Limits

Preview decoding runs on demand. Reviewing settings reads target stamps and database records synchronously. A disconnected drive or a large batch can take time. Prior recipe data in a staged batch is capped at 32 MiB. Split larger groups before applying. Browser memory targets apply to ordinary browsing, not full-resolution editing or export.
