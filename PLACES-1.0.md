# Places

Start from the photographs selected in the browser. Places reads available embedded coordinates and timestamps. Sidecar metadata participates when **Read XMP** is enabled. Local GPS edits take priority and are bound to the photo path and file identity. Moving or replacing a photo may require reassigning the location.

## Find and edit

- Check photos in the list. **Tagged** selects photos with coordinates, including private pins. **Missing GPS** selects the rest. **Select inside map bounds** selects all non-private locations within the current map, including previously unchecked photos. Pan and zoom to change the bounds. **Pin** centers a non-private photo.
- Click the map or enter decimal latitude and longitude. North and east are positive. Choose **Assign to checked**. Dragging a name moves one photo by default. Turn on **Drag a checked photo to move all checked photos** to assign a group to the same point. Dragging an unchecked name still moves just that photo. **Clear checked** stages removal of local coordinates.
- One new location appears immediately as a draft. Replacements, removals and batches of changes open a review with counts and a before-and-after list. Private coordinates are concealed in the review. Choose **Apply GPS drafts** or **Back without applying**. The same rules apply to GPX matches.
- **Undo GPS change** reverses the most recent unsaved operation, including all photos in a group. Changing the selection leaves undo available. History holds up to 32 operations and 100,000 changed locations in total. Split larger groups before applying. Saving locally clears the draft history.
- Review the edited markers. **Save GPS edits locally** saves all changed rows, including any you later unchecked. Closing without saving discards drafts.
- Use **Select checked in browser** to return the checked photographs to the browser. Save or discard pending changes first.

## Tiles and offline places

The built-in [Natural Earth](https://www.naturalearthdata.com/about/terms-of-use/) overview works offline. Country outlines and city positions are generalized at 1:110 million scale. For street-level placement use detailed local tiles. Restore the built-in map to release local tiles or disconnect a server. Choose a local XYZ tile folder or raster MBTiles database. An optional self-hosted server sees requests for the visible area. Use local tiles when the location must stay private.

Under **Saved places, radius and privacy**, give the pin a name and a radius in kilometres. Save it, then use **Select inside** or **Select near pin** to filter the current group by great-circle distance. **Forget** removes the saved entry.

**Find nearest place in file** searches a local, unpacked GeoNames text file or a UTF-8 tab-separated file containing name, latitude and longitude in that order. The result is the nearest listed point and distance. No online reverse-geocoding service is used. It is an estimate, not a verified address.

## GPX

Choose a GPX file containing timed track segments. The maximum input size is 24 MiB. Set a fallback camera UTC offset in minutes for photos without a recorded offset. For example, use +120 for UTC+2. Set a clock correction in seconds if the camera clock drifted. A positive correction advances the photo's matching time without changing its metadata.

**Match checked photos to track** stages coordinates from exact times or interpolates between adjacent points within the same segment and maximum gap. It handles date changes and the antimeridian. Matching uses whole seconds. Out-of-range photos, missing times and long gaps leave the existing draft unchanged. Check the result before saving. One fixed offset cannot represent an entire trip across daylight-saving changes.

## Privacy and sidecars

A **Privacy zone** hides photo markers within its radius and excludes those points from GPS write plans by default. To clean the extension-specific sidecars, check **Remove GPS and place fields**. Review the property names and counts before confirming. This removes recognized EXIF GPS fields including altitude and destinations, Photoshop city, state and country, IPTC location and country code, structured IPTC locations and Dublin Core geographic coverage. The review conceals removed values. Checked photos outside the zone still participate in normal GPS edits. Uncheck them if you want to review only private photos.

With XMP reading enabled and all drafts saved, choose **Review GPS sidecars**, check the changes and click **Write reviewed GPS sidecars**. Outside zones, normal edits and pin clearing affect only latitude and longitude. Zones match each photo's current pin. Missing pins or old coordinates in another packet can escape the match. Use [File Info](METADATA-1.0.md) to review all selected sidecars independently of pins.

The local catalog retains precise pins and named zones without encryption. Anyone with catalog access can still select private photos by area. Originals, shared sidecars, dated backups, captions, keywords and custom fields can reveal locations. Inspect the specific files before sharing. Neither action sanitizes a folder or removes embedded GPS.

## Developer checks

Run `cargo test --release --offline places::` and `cargo test --release --offline metadata::tests::gps_batch`. These exercise GPS conversion, file identity, invalid coordinates, privacy radii, GPX offsets, antimeridian interpolation, stale files and sidecar backup recovery without accessing the photo collection.
