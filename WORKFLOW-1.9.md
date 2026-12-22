# FastBridge 1.9 · Editing across a shoot

## RAW + JPEG and external editing

**Stack matching RAW + JPEG files** is on by default. Change it in **Preferences → General** (Ctrl+K). Existing saved choices are preserved. FastBridge pairs one visible RAW and one visible JPG or JPEG with the same base name in the same folder. Ambiguous groups stay separate. The **Stacks** menu changes the same saved preference.

Collapsed pairs keep the RAW selected. The thumbnail and browsing preview use the JPEG until the RAW has saved adjustments. If the JPEG cannot be decoded, FastBridge tries the RAW. Click the stack count to expand it and choose a particular file. Ctrl+Right and Ctrl+Left open and close a stack.

Use **Choose application…** in General to select your editor. **File → Open originals in external editor…** and the photo context menu send the original files, including the RAW for a collapsed pair. Export a rendered copy first if you need FastBridge adjustments in another program.

## Bursts and panoramas

Select multiple files to reveal **Stack photos** in the toolbar, or press Ctrl+G. A pair has one offset sheet behind the thumbnail. Larger stacks have two. Click the count in the grid or filmstrip to reveal the members and their positions. The full RAW + JPEG label appears when the thumbnail is wide enough.

Select two or more photos to limit the scope, or leave one selected to consider all visible photos. Choose **Stacks → Auto-stack by capture time…**. Existing manual stacks stay intact. The scan uses embedded capture timestamps, including fractional seconds when available, and separates folders and recorded camera identities. Photos without readable capture times are skipped.

Start with **Burst** (1 second) or **Panorama** (10 seconds). The maximum gap applies between consecutive frames. Moving the slider rebuilds the proposed groups and resets their checkboxes. Review the filenames, uncheck unwanted groups and click **Create stacks**. Timing alone cannot verify visual overlap. To group known segments directly, select them and choose **Stack selected panorama segments**. This organizes the frames without stitching them. Use **Ctrl+Shift+G** to ungroup.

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

## Workflow in the 2.0 development build

### Review a new import

On shorter screens, scanning opens **Choose files**. Switch between List and Contact sheet, set the destination, or return to **Source & destinations** for a backup location and naming options. Switching tabs keeps the checked photos. Changing the source requires a new scan.

Before **Copy and verify**, select **Open a Workflow dry run after successful import**. Choose **Default export** or a saved workflow. The checkbox starts off for each import. After a clean transfer, **Batch Processing** previews the verified primary photos in transfer order. It excludes backups, sidecars and existing files. Both members of an imported RAW + JPEG pair are separate inputs here, even when Browse displays a collapsed stack.

FastBridge checks the original files and destination folders again before starting the file queue. A new folder at the same path can belong to another drive. If a check fails, reconnect the intended drive, inspect any files already exported and repeat the dry run. Existing outputs are never overwritten.

Check the destinations, conflicts and any placement warnings. Only **Run workflow** starts file output. The handoff leaves originals on the card.

If an import stops or reports a problem, check the notices. On the results screen, choose a workflow and click **Dry run imported photos** to review just the verified copies. Finish any earlier export first. If a saved workflow disappeared, select a replacement or explicitly choose **Default export**. You can retry without reading the card again.

For interrupted copies, reconnect the original devices and follow [Verification and repair](IMPORT-1.0.md#verification-and-repair). Choose **Dry run repaired photos** in the repair report. FastBridge passes only the verified primary photo for each successful repair. You can remove the source card after verification. Repaired photos never authorize card cleanup.

If the destination goes offline before Run, reconnect it and choose **Dry run workflow** again. FastBridge checks the original transfer records before starting. If an input changed, review it in Browse. For workflows that filter by rating or label, open the destination folder in Browse first.

### Choose the edits to apply

In **Workflow → Flowchart**, select the **Develop** step of a branch. Each branch can choose its own treatment. Start with **Each photo’s saved edits** to export the selection as edited. Choose **Sync selected settings** to match just the checked groups to the active photo. Light and Colour start checked. If the goal is matching exposure while preserving different white balances, leave only Light checked. Each target keeps its crop, masks and repairs. Any branch offsets apply after the transfer.

| Choice | What happens in the output |
| --- | --- |
| Each photo’s saved edits | Use the active edit and the other photos’ own edits or named versions. |
| Sync selected settings | Merge checked groups into each target’s settings, including a named version if selected. |
| Active global edits only | Use the active global treatment alone, dropping local edits and cropping from the output. |
| All active edits including local tools | Check the active crop, masks and repairs on each other photo in the dry run. Source-specific depth masks cannot transfer. |
| Default development | Render from defaults. |

Use **Dry run workflow** to check the source, settings and destinations. A filter may exclude the active photo from the output while it still supplies the settings. Workflow captures named versions at review time. It reads other working edits at render time. Changes affect exported copies only. Use Develop’s Sync if you want to update the saved edits themselves.

## Review and shortcuts

- Select two or more photos and press **Ctrl+B** or choose **View → Review Mode**. Click a side photo, drag horizontally or use Left and Right to turn the carousel. Press **G** to switch between Carousel and Survey. **View → Survey selection** starts in the grid, with up to nine photos on each page. Left and Right continue across pages. Use **Page Up** and **Page Down** or the page buttons to move one page at a time. **Home** and **End** jump to the first and last candidates.
- Click the front image or press **Space** to inspect native detail. In Survey, click two images to compare two loupes. Drag to move a loupe, click elsewhere on the photo to reposition it or click inside to close it. Choose **Link pan** to move both. Hold Ctrl or Command while clicking or dragging for temporary alignment. Use the wheel over a loupe or the plus and minus keys for 100%, 200% or 400%. By default, moving off the visible page closes that photo’s loupe.
- For a burst, pin a reference with **P**, open its loupe, then open a second loupe on a candidate. Enable **Follow selection** and use the arrows to compare the same relative point across photos. The candidate loupe follows page changes, Hide and Restore. The pinned loupe stays put. Clicking directly on a photo chooses a new inspection point. Save this preference in a custom Review view.
- On a touchscreen, swipe sideways on a card to turn the carousel or move one Survey page. Swipe down in Carousel to hide a candidate. Spread two fingers over the front photo or a Survey image to open its loupe. Pinch or spread again to step between magnifications. Slide the loupe to inspect another area. A tap inside closes it.
- If a preview is unavailable, reconnect the drive and choose **Retry** on the card or press **R** for the selected photo. If the photo is visible but native detail failed, tap the failed loupe or press **R** on the selected photo to retry at the same position and zoom. The other loupe and shortlist stay open. A damaged file may still be unreadable.
- **P** pins one photo. In Survey it stays in the first slot beside up to eight candidates per page. Its loupe remains open when you change pages or inspect a third photo. Click inside the loupe to close it. To release the reference, select the pinned card and press **P** again. Use the **×** below an unpinned Survey photo or press **Delete** on the current candidate to hide it from Review. The file stays on disk. **Backspace** restores it. In Carousel, Down hides and Up restores. **Enter** selects the finalists in Browse. **Esc** cancels the shortlist. Ratings made with 0–5 apply immediately to the foreground photo and survive cancellation.
- **View → Paint keywords** lets you drag over thumbnails. Choose Add or Remove. Commas separate keywords. Each gesture has one organizing undo. Done exits the tool. As with other organizing edits, publish metadata separately if needed.
- **View & adjust** in the editor provides a touch toggle and surround colours. Hold E, S or T and drag on the image for exposure, shadows or temperature. Hold Shift to fine-tune. D cycles normal, dim, black and neutral grey. Click the surround or press Escape to return. The image pixels are unchanged by dimming.
- Camera Raw preferences provide overlay colour and pressure-sensitive brush sizing. Check [detail and masking](DETAIL-1.9.md), [versions, references and exposure matching](VERSIONS-1.9.md) and [client galleries](GALLERIES-1.9.md) for the other workflows.

## Limits

Preview decoding runs on demand. Reviewing settings reads target stamps and database records synchronously. A disconnected drive or a large batch can take time. Prior recipe data in a staged batch is capped at 32 MiB. Split larger groups before applying. Browser memory targets apply to ordinary browsing, not full-resolution editing or export.
