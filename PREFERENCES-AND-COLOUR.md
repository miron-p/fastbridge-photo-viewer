# Bridge preferences and Develop colour review

I opened all 19 pages of Bridge Preferences on this Windows installation and closed the dialog with Cancel. Values below describe this installation. The comparison covers settings by function, including scrolling the Metadata list, without enumerating every file association, metadata tag or drop-down value. FastBridge findings come from the working tree. Recommendations are pending unless the text explicitly says implemented.

## What belongs in the next settings pass

1. **Make camera arrival predictable.** Put Ask, Open Import and Off in Import. Start with Ask. Show whether Windows AutoPlay can launch FastBridge while closed. Opening Import should only preview the source. Keep Copy explicit and card cleanup off. Test camera and reader arrivals together and suppress duplicate prompts.
2. **Make the grid easy to read.** Keep the current one-line layout as the starting point. Offer a second line and a hover card with a live sample tile at the actual grid size. Draw captions below the photo. Reuse available metadata and leave missing fields blank without decoding a RAW for a caption.
3. **Give photographers a short metadata view.** Start with Photo, Rights, Location and Custom, hide empty fields, and allow field selection. Visibility must never change which fields are saved or removed on export. Make label names configurable with an explicit XMP mapping preview.
4. **Protect browsing during long jobs.** Expose background activity through one shared control for import, export and Workflow. Start with Auto. Show active and queued counts and a pause action. Measure latency during concurrent loads before choosing a manual limit. Keep the 400 MB browsing target separate from active rendering budgets.
5. **Make storage understandable.** Show thumbnail and full preview usage, folder exclusions and last cleanup. Allow clearing just full previews while preserving the thumbnail grid. Keep destructive maintenance separate from changing a preference.

## Bridge page by page

| Bridge page | Controls observed | FastBridge today and recommended action |
|---|---|---|
| General | Camera import and double-click to Camera Raw off, Ctrl-click loupe off, 10 recent items, This PC, Desktop, Documents, home and Pictures switches, ZIP extraction location and new window, reset warnings | General covers pairing and external editor. Import has device offers and discovery. Favorites already has shortcuts. Add shortcut visibility, a double-click destination, and reset for dismissed prompts. Defer archive extraction. |
| Advanced | Software rendering, monitor-sized previews, launch at login, language and keyboard presets | Performance includes backend and CPU options, RAM, read-ahead and latency. Develop offers GPU, adaptive preview and 1024, 1600 or 2048 long edge. Shortcuts has bindings and reference. Add automatic sizing with a memory ceiling. Avoid a resident startup process. |
| Applications | Latest or specific Photoshop and missing-application warning | Keep the user-selected external editor. Show its name and a clear repair action for a missing executable. |
| Cache | 50 GB, keep 100% previews on, compact reminder and 30-day purge off | Performance has disk reuse, budget and path. Consider optional expiry for large previews first. |
| Cache Management | Compact, purge 100% or all, change location after restart | Clear preview caches in Settings. The cache menu can bypass a folder and build, verify or purge a selection or scanned folder. Add selective full preview cleanup and location choice. |
| Content | New tab starts at Home with Computer, Desktop, Pictures and custom alternatives. Workspace folder continuity and Content Credentials options | Browse layout offers startup, restore tabs, Review, Details, filmstrip and panels. Add a distinct new-tab destination. Keep the current folder and selection through module changes. |
| Export | Retain 100 jobs and allow 20 in progress | Export defaults and background activity exist. Add shared scheduling and recent job retention. The observed value of 20 is not a performance recommendation. |
| File Type Associations | Search, application by type, hide unassigned and reset | One external editor. Offer optional overrides for RAW and rendered files, with a fallback and reset. Keep OS defaults independent. |
| Interface | Darkest, Dark or Light, image backdrop, UI scaling | Appearance has system, dark and light, brightness, three text sizes, larger touch controls and display ICC. Add independent neutral photo surround and a live sample. |
| Keywords | Parent keywords and Shift exception, hierarchical read on and write off, delimiters | Keyword editing and XMP reading exist. Add explicit hierarchy import and write policies with a round-trip test for pipe-separated paths before enabling writes. |
| Labels and Ratings | Editable Select, Second, Approved, Review and To Do labels, Ctrl rating and label shortcuts, reject and adjustment shortcuts | Five colour names are fixed in organize.rs. Keyboard rating and auto-advance exist. Offer named sets and preserve unknown XMP labels. |
| Media Cache | Audio and video cache, Explorer shortcut, never delete selected, age or size limits | Defer dedicated media storage for a still photography workflow. |
| Metadata | Field tree with file properties, attributes, output, IPTC, EXIF, GPS, Camera Raw, audio, edit history, DICOM, plates and swatches. Hide empty and placard on | Metadata settings control XMP reading. Add separate presentation choices in the Metadata panel with a link from Settings. |
| Output | Open PDF, embedded profile, solo panels, cell size versus spacing, transparency | Put contact sheet options beside the Deliver preview. Save them with output presets. Keep colour profile and transparency choices specific to formats that support them. |
| Playback | New stacks at 2 fps, audio and video autoplay and loop switches | Slideshow already has interval, loop, fill, fade and caption template. Give burst stacks their own playback rate if stack playback is added. |
| Quick Actions | Downloads, specified folder or always ask | Reuse the export destination picker and show the resolved folder before running a quick action. |
| Startup Scripts | Bridge communication and automatic panorama/HDR collection scripts, reveal location, enable or disable individually or together | Keep processing on demand. Put grouping commands in Browse or Workflow. No startup script engine needed. |
| Thumbnails | 1000 MB generation threshold, prefer thumbnails, transparency grid, four optional metadata lines, metadata and video hover | Thumbnails Only, filename, badges, advance, Details columns and one extra folder, format, keyword, camera or label line already exist. Add a second line and hover details. Avoid hiding large originals. |
| Workflow | Retain 100 jobs and allow 20 in progress | Share job limits and history with Export, show the recipe name, destination, status and any failed files in Activity. |

Implementation references include [settings](src/desk.rs), [appearance](src/theme.rs), [import](src/ingest.rs), [cache maintenance](src/maintenance.rs), [labels](src/organize.rs), [activity](src/activity.rs) and [thumbnail layout](src/browser_ui.rs).

## Colour tools

I inspected the same Nikon Z f scene in Camera Raw from Bridge and Lightroom Classic Develop. Camera Raw was at fit and Lightroom at 100%. This was a control and behaviour comparison. It does not establish a pixel match. I cancelled the temporary Camera Raw edits and only changed panel views in Lightroom.

| Task | Adobe observation | FastBridge working build |
|---|---|---|
| Adjust a colour family | Both show Mixer and Point Color, HSL by axis, All and a targeted adjustment control. Lightroom fits eight rows in a narrow column. | Keep direct HSL, Color and Point Color tabs. Click a coloured HSL dot to jump to its three controls. Edited swatches have a dot. Double-click a Color swatch to reset that band. |
| Isolate a sampled colour | Lightroom shows a dropper, sample area, Hue, Saturation, Luminance, Variance, Range and Visualize Range. | One sampled colour, source and result, shift controls, variance and range. Resampling preserves adjustments. Multiple samples and a preview-only range visualization still need work. |
| Grade three tonal ranges | Midtones above Shadows and Highlights, luminance under each, shared Blending and Balance. Global in Lightroom hides both shared sliders. | Same wheel arrangement. Updated rotation, drag readouts and modifier keys. Global hides the shared sliders. Double-click resets wheel hue and saturation. |
| Split tones | Both installations expose the workflow through Color Grading. Adobe describes using Blending 100 with only Shadows and Highlights for traditional split toning. | Keep the dedicated shortcut and shared controls. Blending and Balance are now available there. Reset clears both shared sliders and the two colours. Midtones, Global and luminance values remain intact. Start from a neutral grade for a pure two-colour effect. |

### Reproducible check

1. Start with a neutral grade. In Shadows click below and left of centre for blue. Set Hue 227 and Saturation 58. Set Blending to 100. In Camera Raw the blue cast decreased visibly when Balance moved from 0 to +81.
2. FastBridge previously assigned equal weights to all three tones at maximum Blending. The revised interpolation preserves distinct dark and bright endpoints and a continuous overlap. The automated test checks the blue channel on neutral grey using the settings above, plus ordering and weight sums. Recipes above Blending 50 can render differently. Values at and below 50 retain the previous calculation.
3. Check red at right, yellow above right and blue below left. Drag with Shift to keep hue, Ctrl or Cmd to keep saturation, Alt or Option for fine motion. Check the rim for hue-only movement. Verify that returning to Global leaves the other grade intact.
4. Still pending are a matched export comparison on skin, coloured fabric and neutrals, a high-DPI pointer test, and checks for range visualization and bypass. Use the same crop, display profile and output colour space for those comparisons.

See [FastBridge colour code and tests](src/advanced.rs), [Point Color](src/advanced/point_color.rs), [Adobe's Color Grading guide](https://blog.adobe.com/en/publish/2020/10/20/introducing-color-grading) and [Lightroom Classic Color Mixer](https://helpx.adobe.com/lightroom-classic/desktop/process-and-develop-photos/color-mixer.html).
