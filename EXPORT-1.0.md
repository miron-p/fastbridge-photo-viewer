# Export and print

Open Save Options with Ctrl+S from the browser or Camera Raw.

Start a photo export and return to browsing or editing. Use **Jobs** at the top to see progress, pause, stop or retry unfinished outputs. Two regular photo export jobs can run at once while further work waits. Imports can run at the same time. Choose distinct output names. Existing files are protected. Workflow runs and special delivery projects keep separate controls.

## Reusable workflows and privacy

Choose filename tokens, numbering, metadata, format, resizing, output sharpening and a watermark. Save those choices together as a single preset or open **Workflows** to build a reusable sequence. Workflows leave the destination and current selection to each job. Renaming and credit changes apply to exported copies. Originals and sidecars stay untouched.

### Example workflow for web and print

1. Choose a destination and photo range. Set the naming suffix to `-web`, then click **+ Rename** in Workflows.
2. Set metadata to None and click **+ Metadata**. Choose JPEG, a long edge of 2048 pixels and the desired quality. Click **+ Export**.
3. Change the suffix to `-print` and click **+ Rename**. Choose Copyright and click **+ Metadata**. Select TIFF, disable resizing, and click **+ Export**.
4. Name and save the workflow. **Dry run workflow** previews the names and permitted credit fields of both batches together. Resolve existing destinations and duplicate names before using **Run workflow**.

Each step records a snapshot. **Load** brings a step's settings into Save Options. After editing, click **Replace** on that step. Use arrows to reorder actions. A Rename or Metadata step applies to all later Export steps until another step of that kind replaces it. Each Export starts with the original pixels and edits, avoiding recompression of intermediate copies. A workflow supports up to 64 steps and 32 exports. Individual base-name overrides are ignored in workflows. The regular Save button always runs just the current settings.

By default no source EXIF is copied. Custom EXIF permits copyright, artist, make and model individually. Explicitly clearing a local credit suppresses its embedded value. Optional ASCII overrides replace copyright or artist. GPS, serial numbers, capture time and other source tags are excluded. The format encoder may add resolution, profile and software tags.

Use **Dry run** under File Naming to inspect names, destination collisions and exact permitted EXIF values per file. Hover over a truncated entry for the full text. The check reads metadata in the background. It does not encode files, reserve destinations or validate the contents of a logo. The preview checks for planned filenames in active and waiting jobs in the same destination folder. Choose unique suffixes for overlapping jobs.

## Queue

The active photo comes first, followed by the remaining selected images in export order. Select the whole batch or set a range. A job uses saved edits on other photos unless you explicitly apply the active adjustments to every copy. During export, choose **Add export job** to configure another range, destination or workflow.

**Choose files** selects a separate batch in picker order. **Choose folder** scans the selected directory in the background, sorting supported photos by path and excluding subfolders. Both start with all picked photos selected. Review the range and destination before queuing. The destination stays unchanged when the source changes. Every local file uses its own saved edits when processed, even if the same photo is currently open with unsaved edits. This applies to workflows and contact sheets too. Choose **Original selection** to return to the photos that opened the dialog.

Up to 32 waiting jobs run in order. **Manage waiting jobs** shows the first filename, count, format and destination. Use the arrows to reorder jobs or **Remove** to drop a single waiting job. A workflow takes one queue slot per export step. Pause stops new files from starting after the active files finish. Stop affects the current job. Clear waiting jobs removes pending work. Review queue history when processing ends. Retry unfinished entries, including files skipped by stopping the current job. Next failed job cycles through batches that need attention. Closing the dialog after completion clears the retry list. The queue lives in the current dialog and is not restored after restarting.

### Mixed-size exports

The queue processes one job at a time. Within a JPEG job, FastBridge can process up to three eligible photos concurrently, depending on CPU capacity. A large file, an unsupported fast-path format or a memory-intensive adjustment runs alone. Eligible photos before and after that file can still run concurrently within their respective groups. Screen and Print sharpening can run concurrently for JPEGs resized to a long edge of 2,560 pixels or less. Larger or unresized sharpened outputs and picture watermarks run one at a time. This uses additional memory only during eligible exports.

Selection order determines filenames and numbering, including for retries. Concurrent files can finish in a different order. Repeated destination names are separated so the first selected photo gets the first attempt. The writer still refuses to replace existing files. Pause lets active exports finish. Stop leaves unfinished entries available for retry.

## Watermarks

Choose a text or image overlay and save its position, width and opacity in the workflow. Black and white lettering uses the bundled interface font. Image presets store a local file path. Keep the logo available. Images are limited to 4096 pixels per side. Transparent PNG is recommended. Watermarks are composited before the final output colour conversion.

## Contact sheet PDF

Expand **Contact sheet PDF**. Choose A4 or Letter, orientation, margin in points, rows, columns and optional captions. Choose Name, Number or Both, or type a pattern using `{number}`, `{filename}` and `{stem}`. Numbers continue across pages. Use Number to avoid printing filenames. This separate command creates a multi-page PDF of all selected photos, independent of the range for ordinary exports. The active edit and other saved edits are used. Pages are rendered one at a time at 144 ppi with JPEG compression. Captions are rasterized and can reveal filenames. No source EXIF or watermark is included. An existing destination is never replaced.
