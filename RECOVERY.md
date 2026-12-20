# Recovering a FastBridge catalog

The catalog stores local ratings, labels, keywords, collections, Camera Raw recipes and saved versions, IPTC overrides, local GPS edits and other database-backed preferences. A catalog backup does **not** contain your photographs, videos, XMP sidecars, exports, preview cache or the separate `xmp.disabled` preference file. Keep an independent backup of the photo tree and its sidecars. Keep the catalog backup private because it can contain precise locations, names and file paths.

## Save a verified backup

1. Finish edits with **Done**, wait for pending writes and close other FastBridge windows. Complete any interrupted batch rename first.
2. Choose **File → Back Up or Relink Catalog… → Save verified catalog backup…**. Select a folder on a separate disk. Wait for **Verified** and record the displayed filename.
3. Keep multiple dated backups. Rehearse a restore before a major upgrade, drive change or migration. The backup uses SQLite to include committed data still in the write-ahead log. Copying an open database file by itself can miss those changes.

## Restore to a new profile

1. Use a backup you created and trust. Use the same FastBridge version that wrote the backup, or one you have confirmed can read it. Close other instances. Leave your current profile and the backup in place.
2. Choose **File → Back Up or Relink Catalog… → Restore backup to new profile…**. Select the verified `FastBridge-….sqlite3` file, then choose an empty local folder with enough space for a full copy. Avoid shortcuts, junctions and network storage. On Linux and macOS the volume must support hard links.
3. Wait for **Verified**. The app creates a new `Grainstride/catalog.sqlite3` beneath that folder. Existing profile folders are refused. The restore checks the staged database's integrity, required tables, rename journal and bytes before publishing the catalog. The current window continues to use its original profile.
4. Close FastBridge. To use the restored catalog, start the app with `GRAINSTRIDE_DATA_HOME` pointing to the **parent** of the newly created `Grainstride` folder. This also applies if you open it again later. An ordinary launch without this setting uses the usual profile.

On Windows, open a fresh PowerShell window in the folder containing `fastbridge.exe`. Substitute your chosen folder.

```powershell
$env:GRAINSTRIDE_DATA_HOME = 'D:\Recovered shoot'
& .\fastbridge.exe
```

On Linux or macOS, run this from the directory containing the executable. Substitute your folder.

```sh
GRAINSTRIDE_DATA_HOME="$HOME/Recovered shoot" ./fastbridge
```

The examples leave the system-wide environment unchanged. Close the temporary terminal after use. To keep using the restored profile, use the same startup setting each time. This workflow does not merge databases.

## Check the result

Open a known shoot and verify a rating, keyword, collection, File Info credit, saved adjustment, version and camera crop. Check **Read XMP** in preferences. It defaults on in a clean profile. Check privacy zones and photo locations before sharing. Close and reopen with the same profile setting to check persistence.

If a drive is offline, reconnect it at its former path before checking edits. The catalog matches absolute paths. Restore your original files and sidecars separately if necessary, preserving file sizes and modification times. If paths changed, preview **Relink moved folders** and check every proposed match. Relinking covers only supported catalog entries. Inspect GPS edits and other path-dependent data separately. Preserve the old catalog until you have verified the result.

## If something fails

Keep the source backup unchanged. A failed operation may leave a private `restore.pending` file in the new profile folder. Do not launch that profile or rename the pending file. Retry with another empty folder. If a backup has adjacent SQLite journal files, keep them together and make a fresh verified backup from the original application. Never discard an interrupted rename journal. If the original database is damaged, preserve its entire directory and use an earlier verified backup.

## Regression test

Run `cargo test --release --offline relink::recovery::tests::`. The test creates temporary images, an XMP sidecar and a catalog with committed records in a live write-ahead log. It snapshots the catalog, discards the synthetic source database, restores into a clean folder and starts an isolated test process. That process reads the restored catalog through the app and renders a saved crop and exposure. The parent compares both photos, the XMP and backup byte for byte. Additional cases check an occupied profile, unfinished journals, unrelated databases and truncated snapshots.
