//! Sparse diagnostic labels on the public camera_families PNGs. Each centre
//! names a 5x5 patch inside the selection box, away from the brush paths.
//! These probe interior coverage and leakage, not whole-object IoU.
use super::*;

type Patch = (u32, u32);
struct Scene {
    ext: &'static str,
    height: u32,
    // Two box corners, Keep endpoints and Remove endpoints, in normalized UV.
    gestures: [[f32; 2]; 6],
    inside: [Patch; 12],
    outside: [Patch; 12],
}

#[rustfmt::skip]
const SCENES: [Scene; 4] = [
    // Hamburg facade, including the orange brickwork and sunlit windows.
    Scene {
        ext: "nef", height: 281,
        gestures: [[0.16,0.06],[0.66,0.72],[0.43,0.35],[0.49,0.46],[0.25,0.15],[0.35,0.14]],
        inside: [(88,122),(115,98),(153,107),(116,156),(150,181),(180,158),
                 (182,66),(213,51),(237,70),(226,114),(236,150),(215,188)],
        outside: [(76,47),(90,72),(134,68),(161,44),(184,33),(202,26),
                  (258,47),(263,76),(254,97),(266,121),(261,164),(253,190)],
    },
    // Tree canopy against sky, signage and crowd.
    Scene {
        ext: "arw", height: 281,
        gestures: [[0.035,0.09],[0.69,0.76],[0.32,0.34],[0.42,0.38],[0.18,0.14],[0.26,0.14]],
        inside: [(32,106),(55,86),(86,112),(99,70),(126,78),(162,83),
                 (186,123),(197,89),(214,71),(236,95),(263,108),(88,134)],
        outside: [(34,40),(66,51),(143,34),(193,42),(230,35),(278,48),
                  (119,137),(220,153),(41,181),(103,185),(193,185),(267,193)],
    },
    // Swan boat hull and neck, excluding adjacent boats, water and sand.
    Scene {
        ext: "orf", height: 315,
        gestures: [[0.28,0.30],[0.75,0.82],[0.39,0.61],[0.46,0.63],[0.62,0.39],[0.67,0.42]],
        inside: [(182,116),(185,135),(175,154),(164,176),(172,220),(192,222),
                 (207,214),(223,199),(235,219),(248,201),(263,198),(260,218)],
        outside: [(136,141),(159,111),(206,132),(202,160),(239,124),(301,150),
                  (300,191),(126,192),(134,225),(173,243),(223,246),(266,240)],
    },
    // Canal surface including bright reflections and shadowed water.
    Scene {
        ext: "cr2", height: 280,
        gestures: [[0.035,0.26],[0.93,0.97],[0.3,0.7],[0.45,0.68],[0.71,0.4],[0.76,0.52]],
        inside: [(38,180),(76,163),(131,149),(178,144),(201,164),(233,189),
                 (274,209),(88,216),(125,248),(193,244),(241,257),(315,247)],
        outside: [(38,110),(75,96),(126,91),(182,91),(237,95),(267,115),
                  (281,143),(311,166),(350,123),(378,158),(353,191),(380,212)],
    },
];

#[test]
#[ignore = "requires public RAW samples"]
fn foreground_quality_patches() {
    let files = crate::decode::files(std::path::Path::new("samples")).unwrap();
    let mut totals = [[0usize; 2]; 2];
    for scene in &SCENES {
        let path = files
            .iter()
            .find(|p| crate::decode::extension(p) == scene.ext)
            .unwrap();
        let src =
            crate::decode::linear_recipe(path, &Default::default(), Recipe::default()).unwrap();
        let size = vec2(src.width() as f32, src.height() as f32);
        let aspect = size / size.min_elem();
        assert!((size.x / size.y - 420. / scene.height as f32).abs() < 0.015);
        let mut m = Mask {
            kind: Kind::Foreground,
            locked: true,
            count: 2,
            radius: 2,
            ..Default::default()
        };
        let [a, b, k0, k1, r0, r1] = scene.gestures.map(|[x, y]| pack(vec2(x, y)));
        m.points[..2].copy_from_slice(&[a, b]);
        assert!(m.begin(k0, false));
        m.append_point(k1, 0);
        assert!(m.begin(r0, true));
        m.append_point(r1, 0);
        for mode in 0..=2 {
            let texture = mode != 0;
            if mode == 2 {
                if scene.ext != "arw" {
                    continue;
                }
                assert!(m.begin(pack(vec2(0.25, 0.6)), true));
                m.append_point(pack(vec2(0.58, 0.61)), 0);
            }
            m.select.texture = texture;
            let f = selection::prepare(&m, Some(&src)).unwrap();
            let selected = |patches: &[Patch]| {
                let mut hits = 0;
                for &(cx, cy) in patches {
                    for y in cy - 2..=cy + 2 {
                        for x in cx - 2..=cx + 2 {
                            let uv = vec2(
                                (x as f32 + 0.5) / 420.,
                                (y as f32 + 0.5) / scene.height as f32,
                            );
                            assert!(
                                uv.x > point(a).x
                                    && uv.x < point(b).x
                                    && uv.y > point(a).y
                                    && uv.y < point(b).y
                            );
                            let w =
                                selection::weight(&m, Some(&f), uv, aspect, source_color(&src, uv));
                            assert!((0.0..=1.0).contains(&w));
                            hits += usize::from(w >= 0.5);
                        }
                    }
                }
                hits
            };
            let tp = selected(&scene.inside);
            let fp = selected(&scene.outside);
            if mode == 2 {
                eprintln!("arw with a second exclusion interior {tp}/300 false positives {fp}/300");
                continue;
            }
            totals[texture as usize][0] += tp;
            totals[texture as usize][1] += fp;
            eprintln!(
                "{} texture={texture} selected interior {tp}/300 false positives {fp}/300",
                scene.ext
            );
        }
    }
    for (i, [tp, fp]) in totals.into_iter().enumerate() {
        eprintln!(
            "texture={} interior {tp}/1200 false positives {fp}/1200 balanced accuracy {:.2}%",
            i == 1,
            (tp + 1200 - fp) as f64 / 24.
        );
    }
}
