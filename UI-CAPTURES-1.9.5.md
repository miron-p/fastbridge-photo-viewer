# UI capture notes for 1.9.5

Adobe captures are in `../references/UI-review-195/`. Bridge `B01-large.jpg` is 1086 × 1143 pixels; `B02-grid.jpg` through `B08-filmstrip.jpg` are each 1086 × 1002. `C01-edit-1.jpg` is 1906 × 995. These are capture dimensions, not necessarily comparable application window sizes or display scales.

- `B04-model.jpg` shows four image thumbnails, Model facets and “4 items, 4 hidden”; `B05-nikon.jpg` shows the Nikon D40X facet selected, three image thumbnails and “3 items, 5 hidden”. The fixture contains four RAW files and four XMP sidecars. The hidden counts therefore cannot be interpreted as counts of filtered photographs alone; confirm Bridge's hidden-file and filter accounting before comparing counts.
- `B06-folders.jpg` shows the Folders tab with an expanded hierarchical tree, disclosure arrows, indentation and scrollbars, while the Nikon model filter remains selected. Compare a matched FastBridge folder and filter state.
- `B08-filmstrip.jpg` shows a large preview above one horizontal content strip. The selected `Ordered.NEF` thumbnail has its reject and star controls below the thumbnail and above its filename. Capture hover, touch and selection states before drawing conclusions about interaction.
- `C01-edit-1.jpg` identifies Camera Raw 19.1 and shows `Ordered.NEF` with the Edit panel open, including Light, Color and Effects. Capture FastBridge on the same photo and comparable window and scale; the screenshot alone does not establish rendering equivalence.

These are static references; additional interaction and saved-state checks remain necessary where identified below.

## Matched desktop observations

The installed FastBridge 1.9.5 executable has SHA-256 prefix `8647878A6AF7`; `8ea252cd9a` is the commit shown in its window title. The following describe the captured states, not every possible interaction.

- FastBridge `F01-start-1` starts in the flag fixture folder with a three-star filter active; `F02-comparator-1` shows that scrolling the comparator menu hides the three-star-and-above choices, and `F03-all` shows the cleared state. Separately, FastBridge `F04` onward and Lightroom `L01` show the same four `FBMaskRun` images; Lightroom `L04` shows ≥3 stars with 0 of 4 and an explicit no-results message. `L05-operator-1` shows the actual three operator choices, `L06` shows ≤3, and `L07` shows reset. These support a clear empty-results state and readily discoverable filter controls.
- FastBridge `F04`–`F08` cover the matched `FBMaskRun` grid, `Ordered.NEF`, and W adding and removing it from the Working Set. `F07` shows two strips; Bridge `B08` shows one. Evaluate one strip with a clear source switch while preserving ordering, membership and selection.
- `F09` shows the saved XMP notice. FastBridge displays its default Camera Color and exposure 0; Lightroom `L10` and Camera Raw `C01-edit-1` show Adobe Color and +0.75. No migration was applied in this comparison, so it does not establish rendering parity.
- Despite their filenames, `F11`–`F14` remained in Crop, including the double-click attempt. `F15` shows a new Heal correction, `F16` the eyedropper, and `F17` an unsaved luminance overlay with values 25/38/63/75. Further matched interactions and saved-state checks are needed.
- Lightroom `L10` shows mixer and grading. `L11`–`L17` include floating panels in the `-2` captures and menus in the `-3` captures, including the Bright tones child, overlay on/off, Add, Subtract and context-menu Intersect. Use these to evaluate clear group and component controls; do not infer mask equivalence from the controls alone.
- Camera Raw `C05-component-1` and Lightroom `L13-component` show the Bright tones component with range handles 40/60 to 90/100 and exposure −0.80. `C06-overlay-1` and `L14-overlay` show the overlay on. `C04-bright-2` shows Add and Subtract, and `C08-context-3` shows Intersect. Make group and component selection, operations and overlay state clear in FastBridge; compare saved masks and overlays before claiming equivalence.
- Camera Raw `C14-source-1` shows two linked repair circles at 100%. The endpoints remain unchanged in `C15`–`C17` despite the drag attempts; these captures do not establish that the source moved. Make source and destination distinguishable, then retest movement with visible before and after positions.

## Further live checks

- FastBridge `F18`–`F20` show overlay and Add states; `F21` shows the 100% overlay still present after undo. Saved-state and cross-app overlay comparison remains open.
- FastBridge `F22`–`F25` show native Heal: the `F23` to `F24` drag moved the source from approximately (594, 440) to (738, 382), while the target stayed near (710, 555); `F25` Refresh returned the source. `F26`–`F27` were cancelled. Camera Raw's separate drag attempt above did not demonstrate movement. Lightroom `L23` shows Remove at 100%.
- Lightroom `L20`–`L21` show double-click exiting an unchanged crop; FastBridge `F14` remained in Crop. Test handles, drags and outside double-click separately.
- Camera Raw `C25`–`C26` show a populated timestamp snapshot and its actions; `C35` was cancelled. A full history and named-snapshot comparison remains open.
- Bridge `B12`–`B13` show a collapsed and expanded stack with a count badge; `B14` shows ungrouped items. `B15` shows mixed metadata and `B16` keywords without a mixed check. `B26` and `B29` show four local JPEG exports completed.
- FastBridge `F30`–`F33` show Deliver and Save Options: the path is truncated and dry-run is buried; no FastBridge export was run. `F34` shows Workflow. An actual export and failure/recovery comparison remain open.
- `F36`–`F38` show no camera and a folder import preview; `F39`–`F41` show completion in Browse. Four destination copies were independently hash-matched. On repeating the same destination, `F44` still selected four until `F45` used Select only new files, which excluded all four as “Already present · identical”. Indicate duplicates proactively after destination selection, preserve sources, provide a destination link and keep progress compact so navigation stays in place. Cancellation, errors and camera import remain to be checked.
