//! A display change invalidates each cache independently. Monitor values
//! never become the input to the next display conversion.
use super::{DisplayOp, MONITOR, texture};
use crate::egui;
use std::{cell::Cell, sync::Arc};

thread_local! {
    static REVISION: Cell<u64> = const { Cell::new(0) };
    static MAIN: Cell<u64> = const { Cell::new(0) };
}

pub(super) fn install(op: Option<DisplayOp>) {
    MONITOR.set(op);
    REVISION.set(REVISION.get().wrapping_add(1));
}

pub(super) fn main_changed() -> bool {
    let revision = REVISION.get();
    MAIN.replace(revision) != revision
}

#[derive(Default)]
pub(crate) struct Stamp(u64);

impl Stamp {
    pub fn changed(&mut self) -> bool {
        let revision = REVISION.get();
        std::mem::replace(&mut self.0, revision) != revision
    }
}

// For bounded, transient previews only. Reuse an Arc when no transform is
// necessary. Thumbnails and full resolution tiles are evicted instead.
pub(crate) struct Preview {
    original: Arc<egui::ColorImage>,
    handle: egui::TextureHandle,
    stamp: Stamp,
}

fn mapped(original: &Arc<egui::ColorImage>) -> egui::ImageData {
    egui::ImageData::Color(
        texture(original)
            .map(Arc::new)
            .unwrap_or_else(|| original.clone()),
    )
}
impl Preview {
    pub fn new(ctx: &egui::Context, label: &str, img: egui::ColorImage) -> Self {
        let original = Arc::new(img);
        let handle = ctx.load_texture(label, mapped(&original), Default::default());
        Self {
            original,
            handle,
            stamp: Stamp(REVISION.get()),
        }
    }
    pub fn get(&mut self) -> &egui::TextureHandle {
        if self.stamp.changed() {
            self.handle.set(mapped(&self.original), Default::default());
        }
        &self.handle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::colour::{Space, from_bytes};
    #[test]
    fn remap_once_per_cache_and_restore_source() {
        let ctx = egui::Context::default();
        let tile = egui::ColorImage::from_rgb([1, 1], &[255, 0, 0]);
        install(None);
        let mut a = Preview::new(&ctx, "compare", tile.clone());
        let mut b = Preview::new(&ctx, "inspect", tile.clone());
        let id = a.get().id();
        let pending = || ctx.tex_manager().write().take_delta().set;
        drop(pending());
        install(Some(from_bytes(&Space::P3.bytes().unwrap()).unwrap()));
        assert!(main_changed());
        assert!(!main_changed());
        assert_eq!(a.get().id(), id);
        a.get();
        b.get();
        let updates = pending();
        assert_eq!(updates.len(), 2);
        for (_, delta) in updates {
            let egui::ImageData::Color(img) = delta.image else {
                panic!()
            };
            assert_ne!(img.pixels, tile.pixels);
        }
        assert_eq!(a.original.pixels, tile.pixels);
        install(None);
        b.get();
        a.get();
        let restored = pending();
        assert_eq!(restored.len(), 2);
        for (_, delta) in restored {
            let egui::ImageData::Color(img) = delta.image else {
                panic!()
            };
            assert_eq!(img.pixels, tile.pixels);
        }
        a.get();
        assert!(pending().is_empty());
    }
    #[test]
    fn failed_manual_profile_preserves_display_and_caches() {
        install(None);
        assert!(crate::colour::gpu_exposure_compatible(1.));
        install(Some(from_bytes(&Space::P3.bytes().unwrap()).unwrap()));
        assert!(crate::colour::gpu_exposure_compatible(0.));
        assert!(!crate::colour::gpu_exposure_compatible(-1.));
        let mut tiles = Stamp::default();
        let mut framing = Stamp::default();
        assert!(tiles.changed() && framing.changed() && main_changed());
        assert!(crate::colour::monitor(Some(std::path::Path::new(""))).is_err());
        assert!(!tiles.changed() && !framing.changed() && !main_changed());
        assert!(MONITOR.with_borrow(Option::is_some));
        crate::colour::monitor(None).unwrap();
        assert!(tiles.changed() && framing.changed() && main_changed());
        assert!(!tiles.changed() && !framing.changed() && !main_changed());
    }
}
