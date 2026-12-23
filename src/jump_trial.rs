//! Opt-in worker measurements. Never populate a real user's cache.
use crate::{decode, disk::Cache, egui, library::Thumbs};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

fn page(files: &[PathBuf], ctx: &egui::Context, cache: Option<Cache>, start: usize, stage: &str) {
    // Drop RAM tiles between pages to isolate the disk and decoder paths.
    let mut tiles = Thumbs::default();
    let paths = &files[start..start + 24];
    let begin = Instant::now();
    let mut first = None;
    while tiles.len() < paths.len() {
        assert!(begin.elapsed() < Duration::from_secs(60));
        if !tiles.busy() {
            let missing = paths
                .iter()
                .filter(|p| tiles.get(p).is_none())
                .cloned()
                .collect();
            tiles.visible_batch(ctx, missing, cache.clone());
        }
        tiles.poll(ctx);
        if tiles.len() > 0 {
            first.get_or_insert_with(|| begin.elapsed());
        }
        if tiles.busy() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    let elapsed = begin.elapsed();
    assert!(paths.iter().all(|p| matches!(tiles.get(p), Some(Ok(_)))));
    println!(
        "jump,{stage},{start},{:.3},{:.3}",
        first.unwrap().as_secs_f64() * 1000.,
        elapsed.as_secs_f64() * 1000.
    );
}

#[test]
#[ignore = "Requires FASTBRIDGE_SESSION and a fresh GRAINSTRIDE_CACHE_HOME"]
fn distant_pages() {
    let dir = PathBuf::from(std::env::var_os("FASTBRIDGE_SESSION").unwrap());
    let mut files = decode::files(&dir).unwrap();
    files.sort();
    assert_eq!(files.len(), 500);
    assert!(std::env::var_os("GRAINSTRIDE_CACHE_HOME").is_some());
    let cache = Cache::new().unwrap();
    assert_eq!(std::fs::read_dir(cache.root()).unwrap().count(), 0);
    let ctx = egui::Context::default();
    let jumps = [0, 380, 48, 476, 240, 96, 336, 144];
    for start in jumps {
        page(&files, &ctx, None, start, "uncached");
    }
    let mut tiles = Thumbs::default();
    let begin = Instant::now();
    while !tiles.sweep_done(files.len()) {
        assert!(begin.elapsed() < Duration::from_secs(180));
        tiles.poll(&ctx);
        if !tiles.busy() {
            tiles.warm_session(&ctx, &files, cache.clone(), false);
        }
        if tiles.busy() {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    println!("sweep_ms,{:.3}", begin.elapsed().as_secs_f64() * 1000.);
    assert_eq!(tiles.len(), 0);
    assert_eq!(
        std::fs::read_dir(cache.root()).unwrap().count(),
        files.len()
    );
    for start in jumps {
        page(&files, &ctx, Some(cache.clone()), start, "disk");
    }
    for p in &files {
        assert!(cache.read(&Cache::key(p).unwrap(), true).is_some());
    }
}
