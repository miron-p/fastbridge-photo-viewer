//! Run on a disposable eight-RAW fixture. Refuse to reuse output paths.
use super::*;
use std::time::Instant;

#[test]
#[ignore = "Set FASTBRIDGE_TRIAL to the fixture root containing Card"]
fn eight_raw_pipeline() {
    let root = PathBuf::from(std::env::var_os("FASTBRIDGE_TRIAL").unwrap());
    let run = root.join(format!("FB-{}", std::process::id()));
    std::fs::create_dir(&run).unwrap();
    let imports = run.join("Import");
    std::fs::create_dir(&imports).unwrap();
    let start = Instant::now();
    let paths = crate::ingest::trial_import(root.join("Card"), imports);
    let imported = start.elapsed();
    assert_eq!(paths.len(), 8);
    println!("import {:.4}", imported.as_secs_f64());
    let token = speed::Cancel::default();
    let store = speed::Store::new();
    for pass in 0..2 {
        let timer = Instant::now();
        for p in &paths {
            let img = store.read(p, false, false, &token).unwrap();
            assert!(img.img.width() > 0);
        }
        println!("browse {pass} {:.4}", timer.elapsed().as_secs_f64());
    }
    drop(store);
    let start = Instant::now();
    let mut recipe = Recipe {
        exposure: 0.5,
        ..Default::default()
    };
    use crate::advanced::migration as controls;
    let knots = controls::knots(&[(0, 0), (64, 56), (128, 128), (192, 200), (255, 255)]).unwrap();
    controls::curves(&mut recipe.advanced, &[Some(knots), None, None, None]);
    for (field, v) in [
        ("SplitToningShadowHue", 220.),
        ("SplitToningShadowSaturation", 12.),
    ] {
        assert!(controls::apply(&mut recipe.advanced, field, v));
    }
    recipe.clone().validate().unwrap();
    println!("recipe {:.6}", start.elapsed().as_secs_f64());
    let mut reference = Vec::new();
    let fused_first = std::env::var_os("FASTBRIDGE_FUSED_FIRST").is_some();
    for fused in [fused_first, !fused_first] {
        if !fused && std::env::var_os("FASTBRIDGE_FUSED_ONLY").is_some() {
            continue;
        }
        serial_exports(!fused || std::env::var_os("FASTBRIDGE_TRIAL_SERIAL").is_some());
        let dir = run.join(if fused { "Fused" } else { "Separate" });
        std::fs::create_dir(&dir).unwrap();
        let start = Instant::now();
        let tasks = paths
            .iter()
            .map(|p| {
                let mut r = recipe.clone();
                if !fused {
                    let decoded = decode::linear_settings(p, &token, (&r).into()).unwrap();
                    (r.temperature, r.tint) = crate::auto::photo_balance(&decoded).unwrap();
                    println!("balance {} {:.2} {:.2}", name(p), r.temperature, r.tint);
                }
                let mut batch = Batch::benchmark_fixture(dir.clone(), p.clone(), r);
                batch.prefs.auto_white = fused;
                batch.prefs.quality = 90;
                batch.prefs.resize = false;
                batch
            })
            .collect::<Vec<_>>();
        let edit = start.elapsed();
        let (stop, rx) = std::sync::mpsc::channel::<()>();
        let sample = std::thread::spawn(move || {
            let mut peak = 0.0_f64;
            while let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
                rx.recv_timeout(std::time::Duration::from_millis(25))
            {
                peak = peak.max(crate::bench::working_set().unwrap_or_default());
            }
            peak
        });
        Batch::benchmark_group(&tasks, &token);
        let all = start.elapsed();
        drop(stop);
        serial_exports(false);
        println!("render peak MB {:.1}", sample.join().unwrap());
        println!(
            "fused={fused} prepare {:.4} export {:.4} total {:.4}",
            edit.as_secs_f64(),
            (all - edit).as_secs_f64(),
            all.as_secs_f64()
        );
        let mut files = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>();
        files.sort();
        assert_eq!(files.len(), paths.len());
        for (i, p) in files.iter().enumerate() {
            let bytes = std::fs::read(p).unwrap();
            let img = image::load_from_memory(&bytes).unwrap();
            assert!(img.width().max(img.height()) > 2000);
            println!(
                "{} {}x{} {}",
                name(p),
                img.width(),
                img.height(),
                bytes.len()
            );
            if reference.len() <= i {
                reference.push(bytes);
            } else {
                assert!(reference[i] == bytes, "output changed");
            }
        }
    }
}

// Diagnostic engine timings. UI presentation and GPU upload are measured separately.
#[test]
#[ignore = "Requires FASTBRIDGE_FORMATS pointing to disposable samples"]
fn format_latency() {
    let dir = PathBuf::from(std::env::var_os("FASTBRIDGE_FORMATS").unwrap());
    assert!(std::env::var_os("GRAINSTRIDE_NO_DISK").is_some());
    let mut files = decode::files(&dir).unwrap();
    files.sort();
    assert!(!files.is_empty());
    let token = speed::Cancel::default();
    println!("index,format,tile_ms,reuse_ms,source_ms,render_ms,status");
    for (i, p) in files.iter().enumerate() {
        let store = speed::Store::new();
        let start = Instant::now();
        let tile = store.read(p, false, true, &token);
        let first = start.elapsed();
        let preview = store.read(p, false, false, &token);
        let reuse = start.elapsed() - first;
        let recipe = Recipe::default();
        let start = Instant::now();
        let source = decode::linear_settings(p, &token, (&recipe).into());
        let load = start.elapsed();
        if let Ok(ref image) = source {
            std::hint::black_box(develop::render(image, recipe, 1920));
        }
        let render = start.elapsed() - load;
        let status = match (tile.is_ok(), preview.is_ok(), source.is_ok()) {
            (true, true, true) => "ok",
            (true, true, false) => "source_failed",
            (_, _, true) => "browse_failed",
            _ => "multiple_failures",
        };
        println!(
            "{i},{},{:.3},{:.3},{:.3},{:.3},{status}",
            decode::extension(p),
            first.as_secs_f64() * 1000.,
            reuse.as_secs_f64() * 1000.,
            load.as_secs_f64() * 1000.,
            render.as_secs_f64() * 1000.
        );
    }
}
