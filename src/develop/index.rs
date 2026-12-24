//! A basic edit should not reserve the entire mask bank. Field destructuring
//! is exhaustive so a new recipe property cannot be silently discarded.
use super::{Recipe, advanced};
use std::sync::Arc;
macro_rules! compact {
    ($($field:ident:$kind:ty,)*) => {
        #[derive(Clone, PartialEq)]
        pub(super) struct Indexed {
            $($field:$kind,)*
            advanced:Option<Arc<advanced::Compact>>,
            preview_neutral: bool,
        }
        impl From<Recipe> for Indexed {
            fn from(r:Recipe)->Self {
                let preview_neutral = r.preview_neutral();
                let Recipe{$($field,)*advanced}=r;
                Self{$($field,)*advanced:(!advanced::neutral(&advanced)).then(||Arc::new(advanced.into())),preview_neutral}
            }
        }
        impl Indexed {
            pub(super) fn preview_neutral(&self) -> bool { self.preview_neutral }
            pub(super) fn expand(&self)->Recipe {
                Recipe{$($field:self.$field,)*advanced:self.advanced.as_deref().map(advanced::Compact::expand).unwrap_or_default()}
            }
        }
    }
}
compact! {
    soft_tone: bool,
    display_chroma: bool,
    recover: bool,
    camera_colour: bool,
    calibration: [i16; 9],
    refined_detail: bool,
    process18: bool,
    finish_process: bool,
    temperature: f32,
    tint: f32,
    exposure: f32,
    contrast: f32,
    highlights: f32,
    shadows: f32,
    whites: f32,
    blacks: f32,
    vibrance: f32,
    saturation: f32,
    angle: f32,
    crop: [f32; 4],
    turns: u8,
    distortion: f32,
    ca_red: f32,
    ca_blue: f32,
    vignette: f32,
    horizontal: f32,
    vertical: f32,
    luminance: f32,
    chroma: f32,
    sharpening: f32,
    radius: f32,
    detail: f32,
    masking: f32,
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn small_edits_keep_masks_out_of_line() {
        let basic = Recipe {
            exposure: 0.72,
            crop: [0.02, 0.12, 0., 0.04],
            turns: 1,
            ..Default::default()
        };
        let index = Indexed::from(basic.clone());
        assert!(index.advanced.is_none());
        assert_eq!(basic, index.expand());
        let advanced: advanced::Advanced = serde_json::from_str(r#"{"effects":[3,2,1]}"#).unwrap();
        let complex = Recipe { advanced, ..basic };
        let second = Indexed::from(complex.clone());
        let copy = second.clone();
        assert_eq!(copy.expand(), complex);
        assert!(Arc::ptr_eq(
            copy.advanced.as_ref().unwrap(),
            second.advanced.as_ref().unwrap()
        ));
        // Moving the repair array out of Recipe made a relative ratio misleading.
        // Bound both allocations independently so shrinking either is safe.
        assert!(size_of::<Indexed>() <= 160);
        assert!(size_of::<Recipe>() <= 1600);
        println!(
            "EDIT_BYTES {} {}",
            size_of::<Recipe>(),
            size_of::<Indexed>()
        );
    }
    #[test]
    fn benchmark_saved_catalog() {
        if std::env::var_os("GRAINSTRIDE_INDEX_TEST").is_none() {
            return;
        }
        use super::super::{Edits, Stamp};
        use crate::bench;
        use std::{collections::HashMap, time::Instant};
        let basic = Recipe {
            exposure: 0.72,
            ..Default::default()
        };
        let key = |i: usize| format!("photos/2019/shoot/{i:08}.ARW").into_bytes();
        let before = Instant::now();
        let count = 100_000;
        bench::sample("idle", 0.);
        let simple: HashMap<Vec<u8>, (Stamp, Indexed)> = (0..count)
            .map(|i| (key(i), ((100, 5), basic.clone().into())))
            .collect();
        bench::sample("indexed", before.elapsed().as_secs_f64() * 1000.);
        let now = Instant::now();
        for i in 0..count {
            assert_eq!(simple[&key(i)].1.expand(), basic);
        }
        bench::sample("lookups", now.elapsed().as_secs_f64() * 1000.);
        drop(simple);
        let advanced: advanced::Advanced = serde_json::from_str(r#"{"effects":[3,2,1]}"#).unwrap();
        let now = Instant::now();
        let color: HashMap<Vec<u8>, (Stamp, Indexed)> = (0..count)
            .map(|i| {
                (
                    key(i),
                    (
                        (100, 5),
                        Recipe {
                            advanced: advanced.clone(),
                            ..basic
                        }
                        .into(),
                    ),
                )
            })
            .collect();
        bench::sample("color", now.elapsed().as_secs_f64() * 1000.);
        assert_eq!(color[&key(99999)].1.expand().advanced, advanced);
        drop(color);
        // Same paths and values with the old in-bucket storage.
        let now = Instant::now();
        let old: HashMap<Vec<u8>, (Stamp, Recipe)> = (0..count)
            .map(|i| (key(i), ((100, 5), basic.clone())))
            .collect();
        bench::sample("inline", now.elapsed().as_secs_f64() * 1000.);
        assert_eq!(old[&key(99999)].1, basic);
        drop(old);
        let db = rusqlite::Connection::open_in_memory().unwrap();
        db.execute_batch("CREATE TABLE recipes (path BLOB PRIMARY KEY,v TEXT NOT NULL)")
            .unwrap();
        let doc=serde_json::json!({"version":10,"group_revisions":1u64<<63,"finish_revisions":15,"stamp":[100,5],"recipe":basic,"history":[basic,basic,basic]}).to_string();
        db.execute(
            "INSERT INTO recipes VALUES(?,?)",
            rusqlite::params![key(0), doc],
        )
        .unwrap();
        let result = Edits::from_connection(&db).unwrap();
        assert_eq!(result.0[&key(0)].1.expand(), basic);
    }
}
