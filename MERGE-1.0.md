# Photo Merge

Select 2–12 originals with matching dimensions and open Photo Merge. Move a frame up to change the order. The merge reads the original camera or rendered image data without catalog edits. Preview uses an input edge of at most 880 pixels. Export recomputes alignment at the selected size.

## HDR brackets

Put a middle exposure first. Leave translation alignment enabled for small framing shifts. Disable it for stable tripod exposures if there is too little texture for a reliable match. Deghost favours the first exposure in moving areas. The exposure slider adjusts the combined result before highlight compression.

Alignment searches up to about 10% of frame width horizontally and 12.5% of frame height vertically. The merge estimates exposure ratios from unclipped midtones, combines weighted linear samples and crops to the shared area. Exposure brackets need some common midtones. Motion, parallax, rotation and a fully blown subject in every exposure can leave artifacts.

## Panoramas

Arrange one row from left to right with roughly 20–90% overlap. Planar works for translated frames. Cylindrical uses the horizontal field of view of **one frame** and trims invalid edges. Adjust seam feather for the blend width. The merge matches adjacent frames, balances exposure and crops to the common vertical extent. Sparse texture, repeated patterns, close moving objects and strong perspective changes can confuse the alignment. Inspect the saved result at full zoom.

## Size, storage and output

- Choose **Full-size TIFF** to retain decoded input resolution up to 64 megapixels per frame. Registration crops, projections and stitching still change output dimensions. For smaller files or larger sources, leave full size off and set the input edge from 1,024 to 10,000 pixels. The initial setting is 2,400. Smaller inputs keep their original resolution.
- The 64 MP working frame and 100 MP panorama limits are checked during processing. An oversized merge stops with guidance to reduce the edge. Source decoding has its own limits and can require full-resolution memory before resizing.
- Two-frame HDR combines directly into the first image. Larger brackets store four 32-bit values per pixel in memory up to 128 MiB. Beyond that, the merge processes stripes using the system temporary folder. Allow 16 bytes per input pixel there, about 384 MB at 24 MP or 1.024 GB at 64 MP. Normal completion, errors and cancellation close and remove the temporary file. An interrupted process can leave a grainstride-hdr temporary file.
- Panorama stitching grows the existing mosaic and blends one seam at a time. Full-size editing can exceed the browsing memory target. Each 24 MP RGB16 frame needs about 144 MB, in addition to the mosaic, decoder workspace and any projection buffers. Reducing the input edge reduces the working image size.
- **Merge to new TIFF…** writes a new 16-bit RGB TIFF with an embedded sRGB profile and 300 ppi resolution. Existing files are protected. HDR output includes a highlight roll-off and is intended for ordinary displays. It does not retain floating-point scene radiance or camera RAW data.

## Regression coverage

Tests use the bundled Canon RAW to generate brackets and translated panorama crops. They check alignment, exposure matching, seam error, scratch versus in-memory results, 16-bit TIFF round trips and existing-file protection. Additional synthetic cases exercise a 4,128-pixel-wide export, several scratch stripes, two successive panorama seams producing a 7,140-pixel-wide image, size rejection and cancellation. These are functional checks. Peak memory and real handheld capture quality still need measurement on representative hardware.
