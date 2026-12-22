# FastBridge Photo Viewer · Roadmap to 2.0

Proposed milestones from 1.2.2. No release dates or benchmark results are implied. The goal is to make precise local edits fast enough to use on a whole shoot while keeping folder browsing as light as it is today.

## The 2.0 experience

A photographer opens a portrait, draws a loose box around a person, marks a patch of background to exclude and checks the boundary at 100%. They darken the background, click near each eye to refine an iris mask and adjust both eyes together. After Done the grid shows the edit immediately. Returning to the portrait restores the editable masks, including corrections. Opening the next folder runs no portrait or subject analysis.

**Scope** — Local, open-source, deterministic image processing. No training, learned weights, classifiers, identity recognition, biometric database, cloud processing or background photo analysis. No collection scanner. Use a user gesture to resolve intent. Every suggestion must be visible, editable, cancellable and optional.

## Milestones

| Version | Main work | Release test |
|---|---|---|
| **1.3** | Performance baseline and editable mask storage | Open an old recipe, add a new mask, undo, save, reopen and export. Unedited folders allocate no new mask data. |
| **1.4** | Connected Auto Mask, Quick Select and adjustable edges | Paint a red jacket beside a separate red sign. The sign stays outside the mask. Touch, mouse and pen all allow correction. |
| **1.5** | Local RAW adjustments and tone controls | Recover a bright window, warm the interior and inspect clipping without altering the window mask. |
| **1.6** | Guided foreground, background and sky selection | Select a person, animal or product with a box and keep/remove strokes. Inspect edge leakage against a manual reference. |
| **1.7** | Portrait and eye tools | Place two eye anchors, refine each iris, link adjustments and protect catchlights. Weak evidence leaves a manual ellipse. |
| **1.8** | RAW quality, detail and retouching | Compare fit, 100%, GPU, CPU and exported pixels across camera families. Verify dark gradients, portraits and fine edges. |
| **1.9** | Workflow, compatibility and performance qualification | Round-trip old and new recipes, recover a cancelled edit and batch-export mixed files on all four target platforms. |
| **2.0** | Stable editor and browser | Pass the release gates below. Publish supported tools, known limitations, hardware and measured results. |

### 1.3 · Protect the browser first

- Establish repeatable Windows x64, Windows ARM64, Linux x64 and Linux ARM64 baselines. Keep the main view, dockable panels, tabs, drive navigation and shortcuts familiar.
- Preserve the existing six mask slots and their rendering for legacy recipes. Introduce versioned, variable-length groups with stable IDs, names, visibility, reorder, duplicate and delete. Retain the current Add, Subtract, Intersect and Invert semantics.
- Keep small parameters and vector paths separate from large mask tiles. Extend the sparse storage pattern in `src/develop/index.rs` and `src/advanced/indexed.rs`. Avoid embedding a bitmap or large vectors in the copied Recipe value. Cap undo history by bytes and store changes to affected tiles only.
- Save control points, seeds, correction strokes, algorithm version and a reproducible mask representation. Pin masks to uncropped source coordinates. Global tone changes must not silently move a saved boundary. Recompute only on explicit request or a change to that mask.
- Preserve originals and unrelated XMP namespaces. Use a versioned FastBridge payload for edits with no interoperable XMP equivalent. Warn on missing or unsupported mask data. Never overwrite an unreadable recipe with defaults.

### 1.4 · Smart Brush and selection refinement

- Extend Auto Mask in `src/advanced/brush.rs`. Retain the old colour-sampling mode. Add a connected mode that follows neighbouring pixels using perceptual colour distance, luminance and local edge strength. Limit work to the stroke region.
- Add a click-to-select wand, contiguous toggle, tolerance, smooth, feather, expand/contract and an edge overlay. Allow a temporary erase modifier and a visible touch equivalent. Use a movable loupe at the contact point.
- Use small, cancellable tiles with overlap for high-resolution boundaries. Test thin branches, bright halos, repeated colours, texture and backlit hair. Never promise perfect hair isolation.

### 1.5 · Local adjustments and better tone mapping

- Add local temperature, tint, texture, clarity, dehaze, sharpness and noise control to the existing light and saturation controls. Add a local curve, a selected-mask histogram and optional clipping overlays. Make colour and luminance ranges easy to sample and combine.
- Improve the existing master and R/G/B curves with draggable control points, targeted adjustment from the photo, numerical input and independent resets. Keep the existing nine-knot renderer for older edits.
- Introduce an opt-in linear-light path for exposure and white balance before tone mapping. Preserve existing display-referred recipes. Keep curve, mixer and grading panels directly discoverable.
- Verify that changing one mask never changes pixels outside its coverage except for the documented support of spatial filters. Compare full-frame and tiled output at boundaries.

### 1.6 · Guided subject and sky

- Offer **Select Foreground**. Start from a loose box, then allow positive and negative strokes. Compare seeded watershed with a deterministic graph cut using fixed colour/edge costs derived from user samples. No trained segmenter. Select the simplest method that meets quality and latency gates.
- Compute a coarse preview on demand, then refine only a narrow band around uncertain boundaries. Keep a magnetic lasso for manual correction. Lock user-marked pixels, support disconnected inclusions, and derive Background by inversion.
- Offer **Select Sky** from a click or top-edge seed, using connectivity, colour and brightness. Check reflections, snow, white buildings, trees and overcast skies. If the result is ambiguous, ask for another stroke.
- Test one-click proposals as an experiment. A salient object is not necessarily the photographer's subject. Keep manual and guided selection available regardless of experimental results.

### 1.7 · Portrait tools without trained models

- Start with **Eye Assist**. Click inside an iris or drag a small search box. Use radial gradients, pupil contrast and ellipse fitting within that region. Provide editable centre, radius, rotation, eyelid exclusion, catchlight protection and red-eye correction.
- Add **Portrait Mask**. Two eye anchors or a rough face oval provide position and scale. Refine the outline with edge and sampled-colour constraints. Manually exclude eyes, lips, hair and glasses. Avoid fixed skin-colour thresholds.
- Test a separate **Find eye pair in this box** prototype using geometry and symmetry. Reject weak candidates. Do not silently retouch an image. Full-frame automatic face detection is outside the committed scope.
- Evaluate across skin tones, iris colours, profiles, age groups, glasses, closed eyes, shadows and multiple people using consented or appropriately licensed images. Report misses and false suggestions by condition. Drop unreliable automation while retaining the manual tools.

### 1.8 · RAW rendering and retouching

- Improve highlight reconstruction where sensor channels retain information. Inspect per-channel clipping and avoid implying that fully clipped detail can be recovered. Improve highlight roll-off, shadow colour and high-ISO chroma noise.
- Evaluate wider-gamut floating-point working tiles and extended highlight headroom. Keep the legacy path for old recipes and deterministic CPU fallback. Avoid a permanent full-frame floating-point copy.
- Improve traditional edge-masked sharpening, local contrast and luminance/chroma noise reduction. Add a 100% before/after loupe and tune clone/heal source control, dust visualization and spot navigation.
- Compare a fixed set of neutral and adjusted renders from Sony, Nikon, Canon, Olympus / OM System and DNG, then add Sigma and Fujifilm. Include daylight, tungsten, mixed light and backlighting. Use reference charts for colour measurements and manually reviewed images for rendering preference.

### 1.9 · Editing across a shoot

- Make Copy Settings and Sync explicit about global edits, gradients and local masks. Never silently reuse a portrait or subject mask on a different person. Show placement before accepting a copied spatial mask.
- Finish accessible shortcuts, touch-sized targets, pressure controls and keyboard-only selection refinement. Add Preferences for overlay colour, brush behaviour, preview resolution, GPU/CPU choice and memory limits. No analysis at startup.
- Check immediate edited previews after Done, conventional XMP interoperability, missing sidecars, rollback, cancellation and exports. Verify JPEG, TIFF, PNG and WebP with orientation, profiles and metadata intact.

### Separate milestone · Optional gallery hosting

G1–G4 are local web export and manual response workflows. [G5 and G6](GALLERIES-1.9.md) are separate from the desktop 1.9 and 2.0 release gates. Prototype self-hosting first. Evaluate an optional connection to a photographer-owned hosting account with explicit upload review and direct provider billing. No subscription or server is required for ordinary FastBridge use.

## Resource contract

**Unused** means browsing or editing without calling a new tool and without an active saved mask. In that state, target zero analysis jobs, dedicated threads, analysis buffers, GPU textures and shader compilation for these tools. Loading the tool panel alone should be cheap. A small change in executable size or resident code is possible.

**Active** means working on the selected photo. Start with a 1,536-pixel long-edge proxy, one cancellable analysis job, and native tiles only where needed. An 8-bit 48 MP full-frame mask alone takes about 48 MB. Six such masks take 288 MB before any image data. Prefer sparse compressed tiles, shared buffers and bounded GPU uploads. Never retain one full-resolution mask per undo step.

**After use** cancel stale work, drop scratch buffers, release GPU resources when in-flight work completes and retain only the saved edit and normal preview cache. Browser thumbnails should use the cached edited preview. On a cache miss replay committed masks without rerunning subject detection. Measure retained allocations as well as process memory because allocators may keep freed pages.

## Proposed release gates

| Measure | Starting target | How to verify |
|---|---|---|
| Idle browsing | About 400 MB working set, soft target. No new tool-owned allocations or GPU work | Compare the same folders against 1.2.2 with features unused. Track private memory, working set and GPU allocations separately. |
| Browsing latency | Investigate any repeatable regression over 5% in median or p95 | Five cold and five warm runs per build on the same machine and drive. Alternate build order. Record concurrent disk activity separately. |
| Brush response | p95 below 33 ms on the reference device | Measure pointer input to visible overlay, including touch. |
| Guided selection | First usable preview within 500 ms on the reference device | Measure 12, 24 and 48 MP files separately. Allow progressive refinement and immediate cancellation. |
| Resource release | No growing live allocations after 50 open, apply, undo and close cycles | Check live CPU and GPU resources after queues drain. Compare the idle plateau to the same workflow without analysis. |
| Selection quality | Faster correction than a manual brush at equal accepted quality | Compare time, correction strokes, overlap and boundary errors on a held-out set. Include failed proposals. |
| Edit safety | No silent loss of prior edits or originals | Test legacy recipes, crop/rotate, undo, restart, interrupted save and export. Verify original file checksums. |

The targets above are proposals. Set reference devices and record baseline variability in 1.3. Browsing speed remains the first priority. The 400 MB soft target applies to ordinary single-window browsing. Allow higher memory use during intensive edits, multiple windows, batch processing and exports when it improves speed. Measure responsiveness, throughput and recovery after each workload, including repeated runs.

## Technical references

- [Mortensen and Barrett, Intelligent Scissors](https://www.cs.cornell.edu/courses/cs4670/2012fa/readings/mort-sigg95.pdf) for user-guided paths along boundaries.
- [He, Sun and Tang, Guided Image Filtering](https://people.csail.mit.edu/kaiming/eccv10/) for boundary refinement.
- [Timm and Barth, Accurate Eye Centre Localisation by Means of Gradients](https://www.scitepress.org/Papers/2011/33261/33261.pdf) for eye-centre candidates inside a constrained region.
- [OpenCV cascade classifier tutorial](https://docs.opencv.org/4.5.3/db/d28/tutorial_cascade_classifier.html) explains why pretrained face cascades are excluded under the strict no-trained-model rule.
- [Interactive foreground extraction](https://docs.opencv.org/3.4.20/d8/d83/tutorial_py_grabcut.html) illustrates the box-and-strokes workflow. The proposed implementation uses deterministic seeded costs without fitting a classifier.

These references inform the design. No new library or runtime dependency is selected by this plan.