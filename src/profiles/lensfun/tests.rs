use super::*;
use std::fs;

#[test]
fn local_database_matches_compatible_mount() {
    let path = Path::new("vendor/lensfun-0.3.4/usr/share/lensfun/version_1");
    if !path.is_dir() {
        return;
    }
    let index = build(path).unwrap();
    println!(
        "LENSFUN files={} skipped={} entries={} bodies={}",
        index.files,
        index.ignored,
        index.profiles.len(),
        index.cameras.len()
    );
    assert_eq!(index.files, 55);
    assert_eq!(index.ignored, 0);
    assert!(index.profiles.len() > 1000);
    let c = Camera {
        model: "Canon EOS 350D DIGITAL".into(),
        lens: "EF24-70mm f/2.8L USM".into(),
        maker: "Canon".into(),
        focal: 24.,
        ..Default::default()
    };
    assert_eq!(index.cameras.get(&key(&c.model)).unwrap().0, "canonefs");
    let p = index.matched(&c).expect("EF lenses on EF-S camera");
    assert_eq!(p.focal, 24.);
    assert!(p.identity.mounts.contains(&"canonef".to_string()));
    assert_ne!(p.value, 0.);
    for (short, suffix) in [("II R", "II R"), ("EZ", "EZ")] {
        let body = Camera {
            model: "E-PM1".into(),
            lens: format!("OLYMPUS M.14-42mm F3.5-5.6 {short}"),
            focal: 14.,
            ..Default::default()
        };
        assert!(index.matched(&body).unwrap().model.ends_with(suffix));
    }
    for path in crate::decode::files(Path::new("target/colour087")).unwrap_or_default() {
        if let Some(meta) = camera(&path) {
            println!(
                "LENSMATCH {} {} {} {:?}",
                crate::name(&path),
                meta.model,
                meta.lens,
                index.matched(&meta).map(|p| &p.model)
            );
        }
    }
}

fn lens(mount: &str, crop: f32) -> String {
    format!(
        r#"<!DOCTYPE lensdatabase SYSTEM "lensfun-database.dtd">
    <lensdatabase><lens><maker>Canon</maker><model>Canon EF 24-70mm f/2.8</model>
    <mount>{mount}</mount><cropfactor>{crop}</cropfactor>
    <calibration><distortion model="poly3" focal="24" k1="-0.02"/>
    <distortion model="ptlens" focal="70" a="-0.01" b="0" c="0"/>
    <tca model="poly3" focal="70" vr="1" vb="1" cr="0.001" cb="-0.001"/>
    </calibration></lens></lensdatabase>"#
    )
}

fn camera_exif() -> Camera {
    Camera {
        lens: "EF24–70mm F2.8".into(),
        model: "Canon EOS 1".into(),
        focal: 65.,
        ..Default::default()
    }
}

#[test]
fn folder_lookup_and_reload() {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("gs-lenses-{}-{stamp}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let files = [
        ("body.xml", "<lensdatabase><camera><maker>Canon</maker><model>EOS 1</model><mount>Canon EF</mount></camera></lensdatabase>".to_owned()),
        ("a.xml", lens("Canon EF", 1.)),
        ("b.XML", lens("Nikon F", 1.).replace("Canon", "Other")),
        ("broken.xml", "<lensdatabase".into()),
    ];
    for (name, data) in &files {
        fs::write(dir.join(name), data).unwrap();
    }
    let index = cached(&dir, false).unwrap();
    assert_eq!(
        (index.files, index.ignored, index.profiles.len()),
        (3, 1, 4)
    );
    let c = camera_exif();
    let p = index.matched(&c).unwrap();
    assert_eq!(p.focal, 70.);
    assert_eq!(p.projection, "ptlens");
    let mut recipe = Recipe::default();
    p.apply(
        &c,
        &mut recipe,
        Options {
            distortion: false,
            ..Default::default()
        },
    );
    assert_eq!(recipe.distortion, 0.);
    assert!(recipe.ca_red > 30. && recipe.ca_blue < -30.);
    fs::remove_file(dir.join("a.xml")).unwrap();
    assert!(Arc::ptr_eq(&index, &cached(&dir, false).unwrap()));
    assert!(cached(&dir, true).unwrap().matched(&c).is_none());
    for name in ["body.xml", "b.XML", "broken.xml"] {
        fs::remove_file(dir.join(name)).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn reject_ties_and_conflicts() {
    let mut index = Index::default();
    for crop in [1., 1.6] {
        let rows = profiles(&lens("EF", crop), &mut index).unwrap();
        index.profiles.extend(rows);
    }
    let mut c = camera_exif();
    assert!(index.matched(&c).is_none());
    c.crop = 1.55;
    assert_eq!(index.matched(&c).unwrap().identity.crop, 1.6);
    c.maker = "Sigma".into();
    assert!(index.matched(&c).is_none());
    c.maker = "Canon Inc.".into();
    c.focal = 24.;
    assert_eq!(index.matched(&c).unwrap().focal, 24.);
    c.lens = "EF2470mm f/2.8".into();
    assert!(index.matched(&c).is_none());
    c.lens = "EF24-70mm f/28".into();
    assert!(index.matched(&c).is_none());
    c = camera_exif();
    c.focal = 0.;
    c.crop = 1.;
    assert!(index.matched(&c).is_none());
}
