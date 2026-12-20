# FastBridge editing guide

Use a copy of the catalog when testing. Earlier builds cannot open all newer masks. Original photos stay unchanged.

## v14

Select **Masking** and choose **+ Mask**. Try Fine, Soft, Hard or Wash. Right-click on the image while drawing to open the brush palette. Size controls the next stroke. Flow and feather apply to the component. Use Alt or the Erase control for corrections. Enable Contact loupe to inspect the source while holding the pointer down.

**Sample** records starting colour on new strokes. **Connected** follows similar neighbours within each stroke, including erase strokes. **Wand** selects from a click. Enable Include disconnected colors to search the whole frame. Tune Tolerance, Smooth, Feather and Expand / contract. Inspect with Edges and use Add or Subtract for manual corrections.

The connected field uses an image-relative grid up to 640 pixels along its longest side, restricted to the stroke bounds for brushes. Refinement units refer to that grid. Very fine boundaries can disappear. The result is resampled in source space for every output tile. Superseded browser jobs can cancel during selection. The editor overlay still computes synchronously.

The brush hierarchy, overlay and brush controls were reviewed on the Nikon D40X sample in Camera Raw 19.1 from Bridge. The quick palette takes inspiration from [Krita](https://docs.krita.org/en/reference_manual/popup-palette.html).
