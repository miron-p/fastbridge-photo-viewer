# FastBridge camera and card import

Open **File → Import from Camera or Card**. For a mounted card, select its shortcut or browse to a folder. **Preferences → Import** controls automatic discovery, scanning, date folders, default save folders and prefix. Discovery runs only while opening import or explicitly looking for cards. Selecting a source does not start a copy.

The import window keeps **Source** on the left, **Preview** in the centre and **Destination** on the right. Choose a card, camera or folder, check the thumbnails and set a primary folder and optional second copy. The selection total and **Copy and verify** stay below the panels. The contact sheet opens by default. Change thumbnail size with **Size**, or switch to **List** without changing the selection. All three panels remain visible down to 760 x 420 logical pixels. Smaller windows use **Source & destinations** and **Choose files** tabs after scanning.

Click or tap a shortened folder path to see the full location. Once you select a destination and at least one file, check **First target** below the panels for a sample of the resulting folder and filename. Click a shortened example to see the complete path.

Choose **Planned folders** in the Destination column to preview the folder structure. Counts include selected source files in subfolders, including selected sidecars. Select a row to see a sample path for each copy. Change your selection in Preview to update the counts, or return to **Options** to change naming and date rules. This preview creates no folders. Use **Review selected copies** to check existing files and conflicts before copying.

## Choosing a shoot

The first scan collects file identity and modification dates. **Read shoot dates** adds a second background pass over supported photos and opens the contact sheet. It reads EXIF DateTimeOriginal, OffsetTimeOriginal and camera model when the EXIF reader supports the file. It sorts frames by day. A missing capture date falls back to the file modification date in UTC. Matching XMP sidecars follow the image date, preferring RAW over a same-stem JPEG.

Expand **Dates and shoots** in Preview to see date and grouping controls. Use the date buttons to fill a single-day range, or enter two inclusive YYYY-MM-DD values and click **Select range**. The checkboxes control individual files. Clicking a thumbnail opens a scrollable preview with a zoom slider. The 1600-pixel preview is suitable for selection, not full-resolution focus inspection. Use List to see relative paths. Recheck the selection after **Select only new files**, which replaces the current selection. Matching sidecars have separate checkboxes.

## Naming, camera presets and metadata

Enable **Date folders** for a dated destination. Under **Naming and XMP**, set a session subfolder and optionally shift dates to a fixed offset in minutes from UTC. Missing offsets preserve camera local time. No timezone or daylight-saving rules are inferred.

The prefix accepts {date}, {camera} and {session}. FastBridge preserves the original filename and source subdirectories. For example, prefix {camera}-{date}- and session Portraits can produce 2026-07-12/Portraits/DCIM/101PHOTO/E-P3-2026-07-12-P7120042.ORF. Inspect the first target before copying.

Reading shoot dates suggests the first available camera model as the preset name. Choose a unique name and save. Templates store naming, date options, keywords and copyright in the local catalog. They never store card cleanup permission. New keywords and copyright go only to newly created extension-specific XMP sidecars, such as IMG0001.NEF.xmp. Each packet is read back for verification. Existing shared or extension-specific sidecars are preserved.

### Mixed-camera cards

After **Read shoot dates**, expand **Naming and XMP**. Each detected camera model has a dropdown. Link each exact EXIF model to one of the saved presets. Choose **Manual settings** to remove a link. The catalog remembers model links. Overwriting a preset also changes the settings used by its linked camera models.

Enable **Use linked presets for each camera model** for this import. The summary above the file list shows how many photographs use each model and which preset applies. Paired XMP sidecars inherit the photo’s model and date. Missing or unmatched models use the current manual settings. A preset button loads the manual settings. To apply a single template to the whole batch, turn off model matching.

Both destinations use the same per-file plan. Read shoot dates again after changing the source. When repairing an earlier import, use the same model links and templates as before. Metadata notices appear separately from copy counts.

## Verification and repair

Choose separate destination and backup folders. FastBridge checks available space for missing files before transferring. The estimate excludes filesystem overhead and generated metadata. Free space can change during copying. A successful copy requires the original to remain unchanged, a flush, and a separate byte-for-byte read. Duplicate or conflicting paths are skipped.

If a backup was disconnected, reconnect it, scan the same source and restore the same naming and destination settings.

1. In the **Destination** panel, choose **Review all copies** to include unchecked files, such as incomplete pairs excluded by **Select only new files**. **Review selected copies** limits the check to checked rows. Both reviews are read-only.
2. Check the source and proposed destination on each line. Hover over long paths to read them in full. Files missing everywhere stay out of repair. Use ordinary import for them. If a copy or matching partial exists, FastBridge can fill a missing member at the other destination.
3. Check the proposed write count and space needed. **Back** preserves your selection. **Confirm reviewed repairs** checks available space for the whole plan, accounting for both copies on a shared volume. It rechecks each file before writing. A changed item is skipped and reported. Review it again.
4. **Stop** checks for cancellation between 4 MiB transfer chunks. A device operation already in progress may still take time. Stopped batches keep completed copies and cannot authorize card cleanup. If interrupted, inspect the report, reconnect any disconnected disk, then review again using the same settings. Completed work stays on disk. A stopped verification can leave a file awaiting a full comparison.

An interrupted file is eligible for recovery only if every byte matches the beginning of the source. FastBridge reads the verified prefix from the partial file, takes the remaining bytes from the original, then reads the complete result back against the original. It saves the complete file under **FastBridge Recovered** inside the same destination, preserving the planned relative path. The earlier partial stays untouched. Reserve space for a complete additional copy. Review the recovery paths shown in the report.

An existing complete recovery is checked and reused. If recovery itself was interrupted, the next review checks the previous attempts and proposes a new folder such as **FastBridge Recovered (2)**. It uses the longest matching prefix and keeps every prior attempt. Conflicting bytes or 32 occupied recovery paths without a complete copy block that item for manual inspection. Repair cannot replace or remove existing files, regenerate optional XMP, or grant card cleanup eligibility. Copies can reside on the same drive, but independent backups require separate devices.

After a repair, choose **Dry run repaired photos** to check a workflow for the verified primary photos in that repair batch. If only a backup was missing, the workflow uses the verified primary. If the primary was partial, it uses the complete file under **FastBridge Recovered**. Backups, sidecars, skipped conflicts and photos already complete at every destination stay out of this list. The repair report always requires a manual dry run, even if you enabled automatic review for ordinary transfers. Check the planned outputs before choosing **Run workflow**.

Card cleanup remains optional and separately confirmed on eligible Windows removable media. No automatic deletion or formatting occurs. Repaired and previously existing files never count as newly verified transfers for cleanup.

## Native Windows portable devices

For a PTP camera or MTP phone that appears under This PC without a drive letter, expand **Cameras and phones**. Unlock the device and allow photo access on it. No device action is triggered by connecting a cable or opening the panel.

1. Select **Find USB devices**. Windows may also list other registered portable devices.
2. Click **Scan** beside the desired device. A background worker requests read-only WPD access. The list includes supported photographs and XMP sidecars. Other objects, inaccessible items, unsafe names and items without usable size or persistent identity information are excluded. The scan stops above 100,000 objects.
3. Choose a **Local staging** folder on a fixed drive. Check the desired photos and related sidecars. All supported items start checked.
4. Click **Stage and verify**. FastBridge checks free space, creates a new Device folder, and groups files in numbered folders to keep same-name items from different device folders apart. It writes each file under a temporary .part name, flushes it, then reopens the camera stream and compares every byte. The original filename is committed only after both reads agree and object identity checks pass.
5. Review the staged photos using the contact sheet. Continue with the normal import to the destination and optional backup. Staging and final copies need separate disk space. Keep the staging folder until the final copies have been checked.

This route does not send shutter, delete or format commands. It cannot grant card cleanup for camera originals. Camera firmware or drivers may deny read-only sessions, change identifiers between sessions, or refuse a second stream. In that case the transfer stops. Preserve the originals, inspect the staging folder, and use the mounted-card workflow if necessary. Stopping waits for pending device calls to return and can leave partial files. Never rename an incomplete .part file as a verified photograph.

## Finding a shoot

Choose **Read shoot dates**. In the contact sheet, pick a shoot by day and capture time. A new day or a gap longer than one hour starts a new group. Set **Split after** to 30 minutes, one hour, two hours or four hours. The same offset conversion used for dated folders applies when enabled and known. Photos without capture times remain in the full list. The session selector never guesses a time from the file modification date.

**Show shoot only** filters thumbnails without changing checked files. **Select shoot** replaces the selection. **Add shoot** combines sessions. Both skip rows already flagged as existing. Confirm the full selected count before starting the copy.

## Optional USB camera and tethered capture

**USB camera • gphoto2** accepts a trusted local [gphoto2 executable](https://manpages.debian.org/bookworm/gphoto2/gphoto2.1.en.html) and an explicit staging folder. Connect a single supported device. On Ubuntu on this PC, click **Use local gphoto2** to select the private 2.5.32 installation. It lives under ~/grainstride-build/camera. The application also checks /usr/bin on native Linux. Selecting the helper never initiates a transfer. WSL did not expose a USB bus during testing. The Windows build continues to offer native WPD for camera browsing. Hardware support and permissions depend on the local backend. Each mode requests that camera files be kept. Check that the camera is configured to write to its card.

- **Download all to staging** requests existing files.
- **Listen to shutter • 15 min** starts an optional event listener. Press the physical shutter yourself. No shutter command is sent by the listener. FastBridge shows the latest settled photo in the running dialog. It checks for a stable filename, size, timestamp and file identity before decoding a preview up to 1024 pixels. A burst may skip intermediate previews. This is a review of incoming files, without a live sensor feed.
- **Release shutter and download one** explicitly requests a single exposure from the camera.

While listening, wait for the last preview before pressing **Stop**. Stop terminates the helper. Only photos already observed as stable and unchanged are offered for import after cancellation. The final numbered frame also must pass a full decode after a forced stop. A file still arriving can remain in staging and require inspection. File stability is a preview heuristic, not byte verification against the device. Successful session completion opens the contact sheet. No subsequent import starts automatically.

Each action creates a new local staging directory with numbered names. Reserve enough space before starting. Review the files in the contact sheet before copying. The normal verification covers staged files to destinations only. Keep the originals and staging folder until the results have been checked. Stopping can leave incomplete staging files. Physical camera capture and direct camera transfers still need hardware testing.

## Developer checks

Run `cargo test --release --offline ingest::` from the project directory. On Windows this includes synthetic portable-device stream tests for truncation, surplus bytes, changed data, cancellation and unsafe filenames. The tether tests use synthetic PNG frames and argument checks for the manual-shutter listener. A separate Linux integration check, `bash linux-camera-test.sh`, runs gphoto2 against its Directory Browse driver with an explicit temporary disk port. Two JPEGs have the same camera filename in different directories. A Nikon RAW accompanies one JPEG. The test verifies two output folders, checks that a second import skips the duplicates and compares the three simulated camera files with the original fixtures. Other tests create temporary source and destination trees to check stale source rejection, path containment, per-model presets, prefix recovery, duplicate handling, and cleanup eligibility. None requires a camera or starts device discovery. Real WPD and gphoto2 hardware compatibility still needs validation.

On Windows, the two import handoff tests and two JPEG publishing checks passed using generated photos on a USB exFAT drive. The handoff test drives the three columns at 100%, 125% and 150% scaling. Folder renames simulate unavailable and substituted destinations without unplugging hardware. Moving an individual photo away and back on exFAT can change its file ID. If Workflow reports a change since import, inspect the photo in Browse and start a fresh review before exporting.
