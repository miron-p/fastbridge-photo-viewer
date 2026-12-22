# Web galleries and client proofs

## Review a local site in the 2.0 development build

In **Deliver → Web Gallery** or **Client Proofing**, arrange the photographs and choose a separate empty output folder. Keep the delivery project outside the site. Select **Review local gallery…** or **Review local proof…**. FastBridge prepares the JPEGs in temporary storage and leaves the destination unchanged until you approve.

The review lists added photos, changed edits, missing previews that can be repaired and reused photos. **Changes only** starts enabled. Clear it to compare every public number with its private source filename. The summary shows the new JPEG count and size and whether the page itself will change. Changing the title or order can update just the page.

Use **Cancel** or Escape to discard the preview. **Publish local gallery** or **Publish local proof** checks the inputs again and writes the local site. Open **index.html** to inspect the result. Save the private project to preserve the numbering and publication history for future updates.

The project workflow creates **unwatermarked previews up to 1600 px**. Updates retain older image files. Use a fresh folder if a photo was removed or previous files must be excluded. Inspect every file before sharing the folder. Nothing uploads automatically.

### If publishing stops

FastBridge writes the page last. If an update stops before that step, the previous page still points to the previous images. For a saved project, reopen it, confirm the destination and review the changes again. If the page changed outside the saved project or the first publication left files in a new folder, choose a fresh empty folder. Keep the existing folder until you have checked the new site.

After cancellation FastBridge tries to remove only JPEGs from the unfinished update that it can still identify and verify. A drive disconnect or a process exit may leave extra files. Inspect the folder before sharing it.

## Publish JPEGs to a separate folder

In **Deliver → Publishing**, choose a destination outside the public gallery,
then select **Check changes**. Review the new and changed photos before
publishing. FastBridge checks the destination again before writing each JPEG.

If a drive disconnects or another folder takes its place, publishing stops
when FastBridge detects the change. Completed JPEGs stay in the original
folder. Save the project to keep their publication history. Reconnect the
original drive, confirm the destination and select **Check changes** again.
FastBridge skips matching published files and flags externally changed files
for review. Choosing another folder requires a new check.

## Standalone website builder in 1.9

Choose photographs in the browser and open **File → Web Gallery and Client Proofs…**. Each build creates a fresh folder in the parent directory you select. Open its **index.html** locally to preview it. At the bottom of the local page, **Preview phone width** opens the site in a 390 px frame. This simulates the layout only. The site needs JavaScript and keeps its images beside the page. You can host the finished folder independently of the desktop application.

**FastBridge 1.9 does not publish or send anything.** A website can expose every file you upload. For private work, keep both the page and its assets behind access controls provided by your host. A folder name, a watermark or a hidden button does not prevent access. Visible photographs can be saved or captured.

## Choose a workflow

| Mode | Output | Client action |
| --- | --- | --- |
| Portfolio · G1 | Thumbnails and previews up to 1600 px | Browse the work in a grid, story or contact sheet |
| Client proofs · G2 | Watermarked thumbnails and previews up to 1600 px | Choose favourites and add notes, then send a small file or text |
| Final downloads · G4 | Previews plus individual JPEGs, ZIP parts or both | Download the approved photographs at up to 2400 px or full resolution |

Choose a title, photographer name, optional public email and logo, then select a light or dark theme. **Cover** moves a photo to the start. Use arrows to reorder. The × removes a photo from this build only. The inventory shows local names and gallery IDs. Hover to check source locations when different cameras reused a filename.

The renderer reads saved edits and creates new sRGB JPEGs without copying source EXIF or XMP. It creates a new PNG for your optional logo. Inspect visible text, faces, licence plates, logo, watermarks and contact details separately. The layout, cover and list are configured for this build only.

A build accepts 1–5000 photographs. FastBridge renders sequentially on demand. A full-resolution export can take considerably more memory than browsing. While the dialog stays open, another build of the same proof or portfolio can reuse unchanged JPEGs from the previous output after checking the source stamp, saved recipe, watermark and previous image bytes. Delivery always renders afresh. Every build creates a new folder and project ID. No live site updates automatically. After cancellation or a failed build, discard the incomplete folder. **Never upload the parent directory.**

## From proofs to approved files

1. Choose **Client proofs**. Enter watermark text, set the favourites limit to the agreed number or zero for unlimited, and choose **Build website…**. Check the finished folder locally. Keep a backup of the FastBridge profile that produced these proofs. The private mapping of public IDs to originals lives there.
2. Upload only the reviewed proof folder to an appropriate host. A client opens a photograph, taps **Choose** and can write a short retouching note. Swipe or use arrows to navigate. **Favourites** narrows the view to the shortlist.
3. Choices start in the open page. **Remember** opts into browser storage on that device when available. **Forget on device** removes the saved copy while retaining the current working selection. Avoid Remember on shared devices. **Send list** prepares the response. The client must still use **Save file** or **Copy choices** and send the resulting favourites.json file or text to the photographer.
4. In the same FastBridge profile, open **Web Gallery and Client Proofs… → Import client choices**. Load the file or paste the text and choose **Review matches**. A response identifies a project, revision and photo IDs. It supplies no trusted source paths. Keep the original message to revisit the selection later.
5. Check each match. The importer refuses unknown IDs, revisions and excess selections. Missing or changed originals are excluded by size and modification time. Changed saved recipes are flagged. Moving a source or using a different profile may prevent a match. Ask the client about ambiguous choices. A response alone does not establish identity or permission to release photographs.
6. **Filter current folder to these choices** replaces the current filter and shows matches in the current folder. Check **Filters** for the selected photo’s note. **Clear** removes the temporary filter. Existing stars and labels are unchanged. For picks spanning folders, repeat in each source folder or review the full matched delivery list.
7. Save final edits, reopen the response and choose **Review delivery of matched files only**. Review the file list and remove anything unapproved. Delivery uses current saved edits and assigns its own sequential filenames. There is no automatic check that retouching is complete. Select individual JPEGs, ZIP or both. ZIP parts are independent archives and the part size is approximate. No RAWs are bundled.
8. Preview the new delivery folder. Check the files and download sizes, then host the delivery separately from proofs. Remove obsolete copies through your host.

## Separate milestone after 1.9 · private hosting and clients

These are proposals. There are no hosting accounts, server processes or billing integrations in 1.9.

### G5 · Private links and online submission

Start with an optional, independently deployable open-source service. The photographer chooses where it runs. The viewer stays offline until the photographer explicitly chooses to publish or check responses. Keep the static export available even when no service is configured.

- Give each gallery an immutable revision. Stage the transfer, verify the expected file list and activate only after a successful review. Leave the previous revision available on failure. Show exactly what a replacement or withdrawal changes.
- Require server-side access checks for every page, thumbnail, preview, download, ZIP and response. Use an established authentication library and HTTPS. Give the photographer explicit controls for invitations, downloads, expiry, revocation and deletion. Keep storage private by default. Access revocation cannot recall files already downloaded.
- Support per-client drafts, explicit submission and a dated receipt. Reuse the local project and photo ID validation. Never release originals, high-resolution images or other clients’ notes in a proof response. Keep manual approval before delivery.
- Provide retention settings, backup and restore, and a way to export responses before removing a gallery. Measure storage and bandwidth use. Do not retain client browsing history by default.

### Optional hosting connections at the photographer’s expense

| Option | Suitable use | Important boundary |
| --- | --- | --- |
| User-managed static website | Portfolios and manual file returns | Publish folder by hand first. A future SFTP or WebDAV connector could transfer files to an account the photographer controls. Private access depends on the host. |
| Self-hosted gallery service | Private links, submissions and delivery | Run the optional service on a server or hosting plan chosen by the photographer. Include a setup test, updates and restore instructions. |
| Managed object storage plus service | Larger galleries and many downloads | Explore S3-compatible private storage behind the service. Check provider capabilities, storage charges, request fees and download costs before enabling. |

For a future connector, the photographer contracts directly with the provider. Show estimated upload bytes, anticipated storage, any known download limits and the destination before confirming. Mark costs unknown where rates are unavailable. Use scoped credentials stored in the OS credential manager. Never embed publishing credentials in the gallery, logs or exported settings. Do not start a subscription, provision paid resources or upload files on account connection.

### G6 · Separate clients within one shoot

Add an explicit recipient-to-photo assignment table, initially empty. Allow manual assignment from the current selection, labels or keywords. Display shared photographs in a separate review section. Never infer identities. Show a preview as each client before publication. Generate each client’s list and archives independently, and aggregate approved selections only in the photographer’s view. Test that changing recipients, revisions or access rights never leaks names, notes, thumbnails or filenames across clients.

## Verification checklist

- Build the three modes from a mixed selection with duplicate basenames, rotated images, edited RAWs and JPEGs. Confirm the chosen cover, layout, order, logo, metadata and watermark in previews and thumbnails.
- Test narrow and wide screens, keyboard navigation, swiping, notes, empty selections, limits, reload with and without storage, blocked clipboard access and manual text return. Test local file opening and an HTTPS test host.
- Return a valid list and check the matching originals, notes and unchanged ratings. Repeat with an older revision, unknown ID, pasted path, oversized input, missing file and changed edit. Verify a fresh build cannot accept a response for a different project.
- Check download dimensions, count and metadata. Extract every ZIP part with an independent reader. Compare the entries to the approved set and to individual JPEGs when both are enabled. Verify no private file paths, source names, originals or secrets occur in the public output.
- Cancel during decode and test an unavailable destination. Verify that no live website was changed. Check ordinary browsing before and after the operation.
- G5 and G6 release checks must include unauthorized direct URLs, revoked and expired access, cross-client requests, interrupted uploads, draft conflicts, backup recovery, unavailable providers and explicit cost approval.
