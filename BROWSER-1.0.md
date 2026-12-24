# Browser tools

Right-click an image for **File Info** (Ctrl+Alt+Shift+I), **Metadata and location**, **Folder cache** or **Manage Files**. Metadata and location includes both Map and GPS and Adobe Migration Report. The Photoshop command appears in the File menu and the image context menu when FastBridge detects a supported installation. It opens originals.

| Checklist | Where to start | Behaviour |
|---|---|---|
| F1 | Filter → Camera and file filters | Expand type, ISO, lens, aperture or capture date. Counts reflect the other filters. Check several values to match any within a field. Different fields must all match. EXIF loads on demand. Missing or unsupported values appear as Unknown. |
| B5 | View → Thumbnail captions → Details columns | Add, remove and reorder fields. Switch to As Details. Save the workspace to keep this arrangement. Long values truncate in narrow views. |
| B6 | Preferences → Keyboard Shortcuts | Choose Browser or Camera Raw, record the old shortcut then the replacement. Conflicting built-in and custom assignments in the selected scope are blocked. Move the other command to a free shortcut first. Clipboard and window controls are reserved. Use Custom function keys for the extra F-key assignments. Esc cancels recording. The optional Bridge preset maps Ctrl+T to Thumbnails Only, Ctrl+Shift+T to New Tab, Ctrl+N to New Window and Ctrl+W to Close Window. Ctrl+Shift+W closes a tab and Ctrl+Alt+T reopens a closed tab in this preset. Changing presets clears browser remaps. Menu, tab, right-click and Camera Raw tool hints follow applied remaps. |
| F5 | Tools → Folder cache | Build, verify or purge current thumbnail and preview keys in a scanned folder or selection. Bypass disk previews and thumbnails for the active folder and its subfolders, including Content 2, the Camera Raw filmstrip and multi-root searches. The bypass also skips building and verifying entries there. Use Purge to remove existing entries. Memory previews may survive policy changes. Old revisions expire under the global budget. |
| B4 | File → Reopen Closed Tab, Ctrl+Shift+T in FastBridge or Ctrl+Alt+T in Bridge | Restore up to 16 tabs closed this session. Tab and session snapshots retain the original grid offset while catalog, XMP and EXIF filters load. The final position is limited by the content height. Clicking or scrolling in the grid or navigating by keyboard cancels delayed restoration. |
| B3 | Window → Detach or dock panel | Move a native panel window to another display. Save a workspace to keep its geometry. Close to dock again. |
| B2 | Window → Second Content panel | Browse another folder with independent back, forward, parent and subfolder navigation. Filter filenames or reverse their order. Double-click or press Enter to open a photo in the main view. |
| F2 | Collections → Multi-folder rules | Add roots and nested All or Any groups. Run or save under a name. The search recursively scans each root, deduplicates paths and applies catalog and XMP updates. F5 rescans the same roots. Clear Filters removes criteria while keeping the combined scope. |
| F6 | Sort → Manual, Stacks → Scrub stack | Drag thumbnails to reorder the current view. Hidden items retain their positions. The catalog stores order without moving files. Drag the slider on a selected stack to expand and step through its members. |
| B8 | Ctrl+Shift+L | Configure fit or fill, fade or instant transition, interval, looping and captions with filename, folder, rating and position. Ctrl+L starts. |
| B10 | File → New Window | Opens a separate app process with an independent cache in RAM. Windows share the catalog. Windows check for committed catalog changes about every two seconds while browsing. Ratings, labels, keywords, saved edits and stacks refresh, as do folder cache exclusions and saved selection sets. Refresh waits for local writes and folder scans. An open Camera Raw draft remains local. Avoid editing the same file or selection set in both windows simultaneously. Only the main process saves the startup session. |
| B11 | Edit → Selection Sets and Pattern | Match visible filenames case-insensitively with * or ?. Save named sets. Recall selects the intersection with the current view. An empty match leaves the selection unchanged. |

These are local tools. No model or cloud service is required. Memory targets apply per browsing process. Large recursive searches, EXIF indexing, additional windows and exports can increase usage.

## Working in Content 2

Click in the second pane to give it keyboard focus. Its title changes colour. Click a thumbnail, Ctrl-click to toggle additional photos or Shift-click to select a range. The arrow keys move the cursor and Shift extends a range. Ctrl+A selects the visible photos. Esc clears the selection and releases keyboard focus. Changing folders, filtering, sorting and refreshing clear the second selection. Refresh with F5 after changes outside FastBridge.

Right-click a selection or use the controls above its thumbnails. **File Info** opens the multi-file metadata editor. **Rate / Label** sets stars, labels and rejection flags or appends comma-separated keywords. These changes are saved in the local catalog. In File Info, **Review ratings only** previews writing explicitly set ratings to XMP sidecars without copying other local fields. Rejected photos use XMP Rating −1. Rejecting clears stars; clearing rejection writes 0 until a new rating is set. Reopen File Info after changing ratings to refresh its snapshot. The number keys set ratings and labels. X rejects the selection and **Clear rejection** removes the flag.

**Organize files** opens the usual file-management preview and confirmation for this folder. **Export** starts Save Options with all selected photos checked and the active one first. Finish or dismiss an existing queue before starting another from this pane. The main menus still operate on the main view.

## Extra keys in the Bridge preset

| Shortcut with the primary browser focused | Action |
|---|---|
| Ctrl+Right or Ctrl+Left | Open or close the active stack |
| Ctrl+Alt+Right or Ctrl+Alt+Left | Open or close all stacks |
| Ctrl+[ or Ctrl+] | Rotate selected photos left or right in the catalog. Original files stay untouched. |
| Ctrl+F1 through Ctrl+F6 | Essentials, Filmstrip, Preview, Metadata, Keywords and Collections in order |
| Shift + backtick | Maximize the panel under the pointer or the Content area. Repeat to restore. |
