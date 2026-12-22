# File Info, IPTC and XMP

Use **File Info** with a single photograph or a selection. The upper area scrolls. The save and review controls stay below the fields. Hover over the filename to see the full path. Camera data is read-only. Catalog overrides take precedence over sidecar values. **Read XMP** must be enabled to inspect and write sidecars. No control changes the original image bytes.

## Editing the selection

The editor covers title, caption, creator, copyright, credit, city, province, country, rights URL, headline, instructions, source, creator role, caption writer, job identifier, location, country code and capture time. Mixed values are marked. Check only fields you want to change.

- **Replace checked values** applies the same value to each photograph. A checked empty field clears it. Leaving a mixed field unchecked preserves all distinct values.
- **Append to each photo** adds text after each existing value with a separating space. Enter just the addition. Blank entries are ignored. Replace structured values such as rights URLs, country codes and timestamps instead of appending to them.
- **IPTC templates** saves checked fields under a local name. Saving the same name replaces that template. Loading a template selects its fields. Check the append or replace mode before saving to the catalog.
- **Save checked fields locally** commits the selection together. A file or catalog change detected during editing stops the save. Legacy nine-field records remain readable. The catalog matches paths, so review older values carefully when filenames have been reused.

## Capture time

Open **Correct capture time**, enter a signed number of seconds and use **Preview shift**. For example, enter −3600 when the camera was an hour fast. The review shows each old and proposed value. FastBridge uses the local override, then the XMP capture time when enabled, then embedded EXIF. The same shift preserves intervals, fractions of seconds and explicit offsets. A missing or invalid time stops the group operation.

**Save times locally** stores the correction in FastBridge. **Review undo** restores the previous displayed timestamp as a local override. Each photo has one undo point tied to its path and file identity. A subsequent correction replaces it. Renaming or replacing the source can make undo unavailable. Undo does not rewrite a previously exported XMP file. Review XMP again to propagate the restored value.

## Publishing sidecars

Save the local changes first. **Review XMP changes** compares saved fields against each sidecar. Rating, label and flat keywords are included only when their replacement checkbox is checked. Review the paths and changes, acknowledge the review and explicitly write the batch. The review covers saved local fields, including edits from earlier sessions.

A photo named DSC0001.NEF writes DSC0001.NEF.xmp. A compatible shared DSC0001.xmp can seed the new packet. Shared files are never replaced. Uppercase .XMP is recognized when the lowercase path is absent. Existing unrelated fields, possibly including GPS, remain in the packet. Complex or repeated properties that cannot be replaced safely are rejected. The per-packet limit is 2 MiB. The retained review data is limited to 48 MiB.

FastBridge preflights the batch, checks identity again before replacing each file and rereads new content. Existing extension-specific sidecars receive a dated .bak sibling. Newly created sidecars have no prior version to back up. The batch is not an all-or-nothing filesystem transaction. A failure can leave completed writes and temporary files. Close other metadata editors before publishing.

To recover, close the application, retain the current sidecar under a different name, copy the appropriate dated backup to the exact original sidecar name, then refresh. For a newly created file, move the new sidecar aside to restore the prior shared-file lookup. Catalog overrides remain separate. Backups and temporary files can contain private information.

## Sidecar privacy before sharing

Open **Sidecar privacy before sharing** above the fields, then **Review privacy cleanup**. This separate action works across the entire selection, including photos without catalog pins. It does not merge saved catalog edits. Standard XMP writes can restore values later.

The basic cleanup removes known GPS properties, IPTC and Photoshop place fields, structured locations shown or created and Dublin Core geographic coverage. The optional checkbox also removes recognized creator and contact details, titles, captions, keywords, credits, rights, person and region tags, owner and serial numbers. Leave it off to retain attribution and licensing. Inspect the property names and removal counts for each packet, acknowledge the review and explicitly choose **Write XMP sidecars**. Removed values stay out of the review text.

This is selective cleanup. Custom namespaces, free text, timestamps, editing history, filenames and other fields can still identify someone. A shared XMP may seed a separate cleaned sidecar. The shared file, originals, local catalog and dated backups keep the sensitive data. Inspect the exact files you intend to share and exclude backups.

## Developer checks

From the project directory run `cargo test --release --offline metadata::`. The tests use isolated files and in-memory records. They exercise backward reading, mixed append semantics, XML escaping and preservation, invalid dates, reversible shifts, a stale two-photo batch that must stop before any writes, and backup contents after a successful retry.