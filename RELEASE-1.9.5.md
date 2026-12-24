# FastBridge Photo Viewer 1.9.5 preview

This Windows x64 preview improves Browse and Develop and expands the reviewed exchange of settings with Adobe applications.

- Develop History can move through past and future edits. The Detail panel offers the existing movable loupe; crop guides can be hidden without losing the selected pattern. Repair controls distinguish an existing correction from a new one.
- Tone Curve shows the input and output of the point under the pointer. Optics provides a direct route to camera defaults and lens profiles. A named Before reference can be identified and reset from the comparison controls.
- New vignette edits apply Highlights to darkening only. Saved legacy recipes retain their previous rendering; a control switches the response explicitly.
- Batch Develop review preserves applicable camera defaults on photos without saved settings and stops when the configured defaults cannot be read or have changed since review.
- XMP review and explicit write-back cover additional supported global and mask settings. Unsupported settings are reported or preserved where documented; they are not silently advertised as equivalent.

The Adobe exchange is a supported subset, not pixel parity. Check the [migration guide](MIGRATION-1.0.md) and [mask compatibility notes](MASK-XMP-INTEROP.md), test with copies, and keep backups of catalogs and originals. The newer recipe format is not readable by older versions; back up the catalog before upgrading and restore that backup if rolling back. Luminance and overlapping-mask overlays, repair appearance, and other visual comparisons remain open. The installer is unsigned. This preview is built for Windows x64; ARM64 and Linux packages are not included in this local build.
