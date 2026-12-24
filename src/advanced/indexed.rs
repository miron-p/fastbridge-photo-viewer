//! Preserve slot positions, including hidden masks and incomplete drafts.
//! New masks share their immutable layer bank.
use super::{Advanced, Finish, Mask, Spot};
#[derive(PartialEq)]
pub(crate) struct Compact {
    depth: super::depth::Map,
    // Most indexed edits have no point curve. Keep its 72 bytes out of the hot record.
    curves: Option<Box<[[i16; 9]; 4]>>,
    curve_inputs: super::point_curve::Inputs,
    free_curves: Option<Box<super::point_curve::Channels>>,
    regions: super::regions::Regions,
    mixer: [[i8; 3]; 8],
    samples: Box<[super::point_color::PointColor]>,
    grade: [[i16; 2]; 3],
    global: [i16; 2],
    lightness: [i8; 4],
    balance: i8,
    blend_offset: i8,
    effects: [i8; 3],
    finish: Finish,
    groups: Option<super::groups::Bank>,
    adobe_masks: Option<Box<Vec<super::migration::AdobeIdentity>>>,
    masks: Box<[(usize, Mask)]>,
    spots: Box<[(usize, Spot)]>,
}
fn sparse<T: Default + PartialEq>(values: impl Iterator<Item = T>) -> Box<[(usize, T)]> {
    let neutral = T::default();
    values
        .enumerate()
        .filter(|(_, slot)| *slot != neutral)
        .collect()
}
impl From<Advanced> for Compact {
    fn from(a: Advanced) -> Self {
        let Advanced {
            depth,
            curves,
            curve_inputs,
            free_curves,
            regions,
            mixer,
            point_color,
            point_samples,
            visualize: _,
            grade,
            global,
            lightness,
            balance,
            blend_offset,
            effects,
            finish,
            groups,
            adobe_masks,
            masks,
            more,
            spots,
        } = a;
        Self {
            depth,
            curves: (curves != [[0; 9]; 4]).then(|| Box::new(curves)),
            curve_inputs,
            free_curves,
            regions,
            mixer,
            samples: point_color.into_iter().chain(point_samples).collect(),
            grade,
            global,
            lightness,
            balance,
            blend_offset,
            effects,
            finish,
            groups,
            adobe_masks,
            masks: sparse(masks.into_iter().chain(more.iter().copied())),
            spots: sparse(spots.iter().copied()),
        }
    }
}
impl Compact {
    pub(crate) fn expand(&self) -> Advanced {
        let mut a = Advanced {
            depth: self.depth.clone(),
            curves: self.curves.as_deref().copied().unwrap_or_default(),
            curve_inputs: self.curve_inputs,
            free_curves: self.free_curves.clone(),
            regions: self.regions,
            mixer: self.mixer,
            point_color: self.samples.first().copied(),
            point_samples: self.samples.iter().skip(1).copied().collect(),
            visualize: None,
            grade: self.grade,
            global: self.global,
            lightness: self.lightness,
            balance: self.balance,
            blend_offset: self.blend_offset,
            effects: self.effects,
            finish: self.finish,
            groups: self.groups.clone(),
            adobe_masks: self.adobe_masks.clone(),
            masks: Default::default(),
            more: Default::default(),
            spots: Default::default(),
        };
        for &(i, v) in &self.masks {
            if i < a.masks.len() {
                a.masks[i] = v;
            } else {
                a.more[i - a.masks.len()] = v;
            }
        }
        for &(i, v) in &self.spots {
            a.spots[i] = v;
        }
        a
    }
}
#[test]
fn sparse_edits_preserve_hidden_masks_and_independent_sources() {
    let mut a = Advanced::default();
    let neutral = Compact::from(a.clone());
    assert!(neutral.curves.is_none());
    assert_eq!(neutral.expand(), a);
    a.curves[2][4] = -4;
    a.balance = 15;
    let color = Compact::from(a.clone());
    assert!(color.masks.is_empty() && color.spots.is_empty());
    assert_eq!(color.expand(), a);
    assert!(size_of::<Compact>() < 256);
    a.masks[1].hidden = true;
    a.more[3].name[0] = b'A';
    a.spots[2].from = Some([400, 10]);
    a.spots[2].to = Some([3000, 3500]);
    a.spots[2].used = 1;
    a.spots[2].path[0] = [12000, 5000];
    a.spots[2].source = Some([[100, 300]; 12]);
    let stored = Compact::from(a.clone());
    assert_eq!((stored.masks.len(), stored.spots.len()), (2, 1));
    assert_eq!(stored.expand(), a);
    println!("COLOR_BYTES {}", size_of::<Compact>());
}
