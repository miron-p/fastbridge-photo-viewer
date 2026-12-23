# Editable masks in FastBridge

## Try a local adjustment

1. Open a photo in **Develop** and choose **Masking → Radial gradient** or press **R**.
2. Drag from the centre to a corner of the oval. Shift constrains it to a circle. Move the diamond to soften the edge. Press **O** to toggle the overlay.
3. Choose **Subtract → Brush** and paint over an object you want to protect. Hold Alt or Option to erase a stroke. **View → Only selected component** isolates the stroke.
4. Choose **Intersect → Luminance range** and drag over a bright area. Move the upper handles to define the selected tones and the lower handles to soften the transitions. Double-click the strip to select all tones. **Show luminance map** shows the selection against grayscale.
5. Adjust Exposure while any component is selected. The sliders apply to the combined mask. Add, Subtract and Intersect run from top to bottom. Invert affects the selected shape.
6. Choose **+ Mask → Color range** for an independent adjustment. Click to sample or drag to average a patch. Shift-click to add up to five samples in total. Click a swatch to remove it when several are present. Refine controls the color tolerance.
7. Use **Layer…** to rename, move, duplicate or delete a component or group. **View → Float mask list** frees space for sliders. Press **Done** to keep your edits.

## Choosing a shape

Use **K** for Brush, **M** for Linear gradient and **R** or **Shift+M** for Radial gradient. Hold Shift while drawing a linear gradient for a horizontal or vertical transition. In Masking, Shift+K adds a brush and Alt+K subtracts one. **Tips** contains brush presets, pen pressure and the contact loupe.

**Change…** replaces the selected shape while keeping its name, operation and adjustments. Choosing another tool clears that shape's geometry and brush strokes. **Add** retains both shapes.

## Brush gestures and undo

A brush drag creates one history entry when you release. During a stroke, Escape cancels the stroke and preserves the existing Undo and Redo history. Losing window focus or receiving a touch cancellation also rolls back the active stroke.

FastBridge follows intermediate pointer movements within a frame, including a quick change of direction. Complex paths still share the component's point budget. At capacity, FastBridge simplifies the path by dropping a point with the smallest local deviation. **Undo stroke** removes the last stroke from the current component. To restore the exact previous geometry after simplification, use the editor's **Undo** immediately after releasing the stroke.

## Compatibility

Existing six-slot edits retain their original colour sampling. Unused rows are hidden. New ranges and edge-aware brush strokes use the decoded source before global tone adjustments. Changing exposure leaves the sampled boundary in place. A different source decode or camera profile can change sampled colours. Positions follow the uncropped image through crop and rotation.

Group edits use FastBridge recipe version 9 with mask format 1. Keep a backup of your catalog before upgrading. Use 1.3 or later to reopen these edits, including photos whose saved history contains groups. Transfer editable settings through FastBridge JSON. The grouping data stays out of Adobe XMP. If the editor reports an unreadable record, preserve the original catalog and settings file for recovery.

## Limits and performance

- A photo can have up to 128 rows including components. Names hold 16 UTF-8 bytes. A brush component holds up to 15 strokes and 64 path points. At the stroke limit, choose **Add brush** to include more of the photo or **Subtract brush** to exclude an area. FastBridge appends an empty brush at the end of the same group and keeps the existing adjustment. Alt or Option erases strokes within the selected brush. Use **Undo stroke** to free space in that brush.
- The editor stores vector controls and sampled colours. Undo revisions share unchanged layers. Active undo and redo have an 8 MiB budget, with another 16 MiB for inactive draft histories combined. Saved history keeps up to 32 revisions within 4 MiB per photo. Old history can expire while current edits remain.
- Browsing unedited files creates no group storage and runs no selection analysis. The browser indexes current edits without restoring undo stacks. Full-resolution editing and export can exceed the 400 MB browsing target.
- Manual brushes, connected selections, guided foreground and range controls run locally. No AI or online service is used.

## Editor memory check

On Windows x64 the release build (0b096391) completed 50 open, adjust and discard cycles in each condition. Each run used a separate catalog and copies of five 420-pixel PNG previews derived from the public RAW samples. The grouped catalog used a luminance mask with a colour subtraction on every file. Both runs verified unchanged file contents. The grouped run also checked the proxy cache for a mask payload.

| After closing the editor | First ten median | Last ten median | Highest sample |
| --- | ---: | ---: | ---: |
| Control working set | 180.23 MB | 180.88 MB | 183.97 MB |
| Grouped working set | 181.20 MB | 182.80 MB | 186.40 MB |
| Control GPU allocations | 5.11 MB | 5.77 MB | 5.77 MB |
| Grouped GPU allocations | 5.24 MB | 5.64 MB | 5.64 MB |

These are samples after returning to the browser. The test does not bound the active editor peak, measure pen latency or prove long-term leak freedom. Median editor cycle times were 76.30 ms for the control and 85.91 ms with grouped adjustments. To repeat from a Windows checkout, run the camera_families release test with the public fixtures, then run `python tools/mask_cycles.py target/release/fastbridge.exe`.
