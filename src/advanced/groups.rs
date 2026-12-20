//! Copy-on-write vector layers. Only edited photos need a bank.
use super::*;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
type Layer = (u64, Arc<Mask>);
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Bank(Arc<Vec<Layer>>);

fn read_layers<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<(u64, Mask)>, D::Error> {
    struct Layers;
    impl<'de> serde::de::Visitor<'de> for Layers {
        type Value = Vec<(u64, Mask)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("a bounded list of mask layers")
        }
        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> std::result::Result<Vec<(u64, Mask)>, A::Error> {
            let mut rows = Vec::new();
            while let Some(r) = seq.next_element::<(u64, Mask)>()? {
                if rows.len() == MAX_LAYERS {
                    return Err(serde::de::Error::custom("Too many mask layers"));
                }
                rows.push(r);
            }
            Ok(rows)
        }
    }
    d.deserialize_seq(Layers)
}

impl Serialize for Bank {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire<'a> {
            version: u8,
            layers: Vec<(u64, &'a Mask)>,
        }
        Wire {
            version: 1,
            layers: self.0.iter().map(|(id, m)| (*id, m.as_ref())).collect(),
        }
        .serialize(s)
    }
}
impl<'de> Deserialize<'de> for Bank {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Wire {
            version: u8,
            #[serde(deserialize_with = "read_layers")]
            layers: Vec<(u64, Mask)>,
        }
        let w = Wire::deserialize(d)?;
        if w.version != 1
            || !(1..=MAX_LAYERS).contains(&w.layers.len())
            || w.layers[0].1.operation != 0
            || w.layers.iter().enumerate().any(|(i, (id, m))| {
                *id == 0
                    || *id > i64::MAX as u64
                    || m.operation > 3
                    || w.layers[..i].iter().any(|v| v.0 == *id)
            })
        {
            return Err(serde::de::Error::custom(
                "Unsupported or damaged mask group",
            ));
        }
        Ok(Self(Arc::new(
            w.layers
                .into_iter()
                .map(|(id, m)| (id, Arc::new(m)))
                .collect(),
        )))
    }
}
pub(crate) fn uses_groups(a: &Advanced) -> bool {
    a.groups.is_some()
}
pub(crate) fn history_bytes(a: &Advanced, prev: Option<&Advanced>) -> usize {
    a.depth.bytes(prev.map(|p| &p.depth)) + bank_bytes(a, prev)
}
fn bank_bytes(a: &Advanced, prev: Option<&Advanced>) -> usize {
    let Some(Bank(rows)) = &a.groups else {
        return if a.more.0.as_ref().is_some_and(|bank| {
            !prev
                .and_then(|v| v.more.0.as_ref())
                .is_some_and(|p| Arc::ptr_eq(bank, p))
        }) {
            size_of::<[Mask; 4]>() + 2 * size_of::<usize>()
        } else {
            0
        };
    };
    let old = prev.and_then(|a| a.groups.as_ref());
    if old.is_some_and(|b| Arc::ptr_eq(rows, &b.0)) {
        return 0;
    }
    let changed = rows
        .iter()
        .filter(|(_, m)| !old.is_some_and(|b| b.0.iter().any(|(_, v)| Arc::ptr_eq(m, v))))
        .count();
    size_of::<Vec<Layer>>()
        + rows.capacity() * size_of::<Layer>()
        + changed * size_of::<Mask>()
        + (changed + 1) * 2 * size_of::<usize>()
}
impl Advanced {
    pub(super) fn layer_refs(&self) -> impl Iterator<Item = (u64, &Mask)> {
        self.groups
            .iter()
            .flat_map(|b| b.0.iter().map(|(id, m)| (*id, m.as_ref())))
            .chain(
                self.masks
                    .iter()
                    .chain(self.more.iter())
                    .take(if self.groups.is_some() { 0 } else { SLOTS })
                    .enumerate()
                    .map(|(i, m)| (1 + i as u64, m)),
            )
    }
    pub(super) fn layers(&self) -> Vec<(u64, Mask)> {
        self.layer_refs().map(|(id, m)| (id, *m)).collect()
    }
    pub(super) fn new_id(&self) -> u64 {
        static NEXT: AtomicU64 = AtomicU64::new(7);
        NEXT.fetch_max(
            self.layer_refs().map(|x| x.0).max().unwrap_or(6) + 1,
            Ordering::Relaxed,
        );
        NEXT.fetch_add(1, Ordering::Relaxed)
    }
    pub(super) fn replace_layers(&mut self, rows: Vec<(u64, Mask)>) {
        let layers = rows
            .into_iter()
            .map(|(id, m)| {
                let old = self
                    .groups
                    .as_ref()
                    .and_then(|b| b.0.iter().find(|(k, v)| *k == id && **v == m));
                (id, old.map_or_else(|| Arc::new(m), |(_, m)| m.clone()))
            })
            .collect();
        self.masks = Default::default();
        self.more = Default::default();
        self.groups = Some(Bank(Arc::new(layers)));
    }
    pub(super) fn mask_at(&self, i: usize) -> &Mask {
        self.layer_refs().nth(i).unwrap().1
    }
    pub(super) fn mask_mut(&mut self, i: usize) -> &mut Mask {
        if let Some(b) = &mut self.groups {
            return Arc::make_mut(&mut Arc::make_mut(&mut b.0)[i].1);
        }
        if i < 2 {
            &mut self.masks[i]
        } else {
            &mut self.more[i - 2]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;
    #[test]
    fn legacy_upgrade_shares_unchanged_layers() {
        let mut a = Advanced::default();
        assert_eq!(history_bytes(&a, None), 0);
        a.masks[0] = Mask {
            kind: Kind::Luminance,
            exposure: 80,
            ..Default::default()
        };
        let mut r = Recipe {
            advanced: a.clone(),
            ..Default::default()
        };
        let src = Linear::from_pixel(8, 8, Rgb([14000; 3]));
        let legacy = develop::render(&src, r.clone(), 8);
        a.replace_layers(a.layers());
        r.advanced = a.clone();
        assert_eq!(legacy, develop::render(&src, r, 8));
        let mut b = a.clone();
        assert_eq!(history_bytes(&b, Some(&a)), 0);
        b.mask_mut(1).hidden = true;
        assert!(!a.mask_at(1).hidden);
        assert!(history_bytes(&b, Some(&a)) < history_bytes(&b, None));
        assert_eq!(Compact::from(b.clone()).expand(), b);
    }
    #[test]
    fn source_range_survives_tone_changes_reopen_and_tiles() {
        let src = Linear::from_fn(24, 16, |x, _| Rgb([if x < 12 { 14027 } else { 50000 }; 3]));
        let mut r = Recipe::default();
        let mut rows: Vec<_> = (1..=12)
            .map(|id| {
                (
                    id,
                    Mask {
                        kind: Kind::Brush,
                        ..Default::default()
                    },
                )
            })
            .collect();
        rows[11].1 = Mask {
            kind: Kind::Luminance,
            locked: true,
            center: 50,
            range: 8,
            exposure: 100,
            ..Default::default()
        };
        r.advanced.replace_layers(rows);
        assert!(valid(&r.advanced));
        let data = serde_json::to_string(&r).unwrap();
        let mut saved: Recipe = serde_json::from_str(&data).unwrap();
        assert_eq!(r, saved);
        for ev in [-1., 0.5] {
            saved.exposure = ev;
            let image = develop::render(&src, saved.clone(), u32::MAX);
            let mut disabled = saved.clone();
            disabled.advanced.mask_mut(11).hidden = true;
            let reference = develop::render(&src, disabled, u32::MAX);
            assert!(image[(4, 8)][0] > reference[(4, 8)][0]);
            assert_eq!(image[(17, 8)], reference[(17, 8)]);
            assert_eq!(
                develop::native_tile(&src, saved.clone(), [6, 4, 12, 8]),
                image::imageops::crop_imm(&image, 6, 4, 12, 8).to_image()
            );
        }
    }
    #[test]
    fn rejects_broken_group_structure() {
        for layers in [
            "[]",
            "[[0,{}]]",
            "[[9,{}],[9,{}]]",
            r#"[[9,{"operation":1}]]"#,
        ] {
            let json = format!(r#"{{"version":1,"layers":{layers}}}"#);
            assert!(serde_json::from_str::<Bank>(&json).is_err());
        }
        let layers: Vec<_> = (1..=MAX_LAYERS + 1).map(|i| (i, Mask::default())).collect();
        assert!(
            serde_json::from_value::<Bank>(serde_json::json!({"version":1,"layers":layers}))
                .is_err()
        );
    }
}
