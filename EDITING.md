# FastBridge editing guide

Use a copy of the catalog when testing. Earlier builds cannot open all newer masks. Original photos stay unchanged.

## v14

Select **Masking** and choose **+ Mask**. Try Fine, Soft, Hard or Wash. Right-click on the image while drawing to open the brush palette. Size controls the next stroke. Flow and feather apply to the component. Use Alt or the Erase control for corrections. Enable Contact loupe to inspect the source while holding the pointer down.

**Sample** records starting colour on new strokes. **Connected** follows similar neighbours within each stroke, including erase strokes. **Wand** selects from a click. Enable Include disconnected colors to search the whole frame. Tune Tolerance, Smooth, Feather and Expand / contract. Inspect with Edges and use Add or Subtract for manual corrections.

The connected field uses an image-relative grid up to 640 pixels along its longest side, restricted to the stroke bounds for brushes. Refinement units refer to that grid. Very fine boundaries can disappear. The result is resampled in source space for every output tile. Superseded browser jobs can cancel during selection. The editor overlay still computes synchronously.

The brush hierarchy, overlay and brush controls were reviewed on the Nikon D40X sample in Camera Raw 19.1 from Bridge. The quick palette takes inspiration from [Krita](https://docs.krita.org/en/reference_manual/popup-palette.html).

## v15

Select the main row of a mask. **Local effects and detail** controls texture, clarity, dehaze, sharpness and noise reduction. **Local curve** has nine draggable points. Double-click a point to reset it. Use the master Curve panel for RGB or individual channels, independent resets, numeric output and targeted dragging on the photo.

Enable **Linear exposure and white balance** to apply those changes before tone mapping with the CPU reference renderer. It evaluates coverage from source colours. Existing display-based masks retain their original rendering by default. Local detail reads nearby source pixels without writing outside the selection.

The optional histogram samples the visible masked area while drawing with the overlay enabled. **Show source clipping** marks black in blue and any clipped channel in red. These are decoded source values, separate from the final image histogram.

## v16

Choose **Foreground** and drag a box around the subject. Start with the subject near the middle. Keep and Remove strokes supply new seeds, including separated features. Invert for the background. Use another mark when similar colours meet, or when the selection is nearly empty. **Sky** selects a connected region from a click or top seed. Use Subtract for unwanted reflections. **Magnetic lasso** attracts your traced path to nearby contrast and closes it on release.

The foreground tool uses a seeded watershed at up to 384 pixels and source-colour weighting along uncertain boundaries. The test suite compares the flood with an exhaustive minimum cut on a tiny separated target. This checks a simple case only. The tool does not recognize objects. Inspect hair, trees, overcast skies and reflections manually. Sky selection uses colour, brightness and connectivity with no sky classifier.

## v17

Select **Eye Assist** and click inside an iris. Inspect the proposed centre and axis ratio. Drag a fresh radius or move the centre, angle and axis pins manually. Upper and lower lid controls trim the mask. Catchlights are protected by default. Red-eye correction starts at zero. Add an Eye Assist component to share one adjustment across both eyes.

**Portrait** starts with a drag between eye anchors or a manual oval. Use Sample on the cheek to restrict the result by colour. Eye and lip exclusions use approximate geometry. Subtract a brush for glasses, stray hair or corrections. Find pair is experimental and searches only inside a user-drawn box. Check every suggestion. There is no background search, trained model or face identification.

Testing includes synthetic irises, blank images and a [public NASA portrait from scikit-image](https://scikit-image.org/docs/stable/api/skimage.data.html#skimage.data.astronaut). These samples do not establish reliability for profiles, closed eyes, glasses, all lighting or a representative range of ages and skin tones.
