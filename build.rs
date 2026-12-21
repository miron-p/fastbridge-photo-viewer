use std::{env, fs, path::PathBuf};
// Build identity is resolved here, never by launching Git from the viewer.
fn git(args: &[&str]) -> Option<String> {
    let output = std::process::Command::new("git")
        .arg("--no-optional-locks")
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
fn build_identity() {
    println!(
        "cargo:rustc-env=FASTBRIDGE_TARGET={}",
        env::var("TARGET").unwrap()
    );
    for path in ["src", "assets", "Cargo.toml", "Cargo.lock", "build.rs"] {
        println!("cargo:rerun-if-changed={path}");
    }
    let mut revision = String::from("source build");
    if std::path::Path::new(".git").exists() {
        for reference in [
            Some("HEAD".to_string()),
            git(&["symbolic-ref", "-q", "HEAD"]),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(path) = git(&["rev-parse", "--git-path", &reference])
                && std::path::Path::new(&path).is_file()
            {
                println!("cargo:rerun-if-changed={path}");
            }
        }
        if let Some(hash) = git(&["rev-parse", "--verify", "HEAD"])
            && hash.len() >= 12
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            revision = hash[..10].to_string();
            match git(&[
                "status",
                "--porcelain",
                "--untracked-files=normal",
                "--",
                "src",
                "assets",
                "Cargo.toml",
                "Cargo.lock",
                "build.rs",
            ]) {
                Some(files) if !files.is_empty() => revision.push_str(" + local edits"),
                None => revision.push_str(" (unverified)"),
                _ => {}
            }
        }
    }
    println!("cargo:rustc-env=FASTBRIDGE_REVISION={revision}");
}

fn main() {
    build_identity();
    let mut shim = cc::Build::new();
    shim.file("src/metadata.c");
    println!("cargo:rerun-if-changed=src/metadata.c");
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
        let (default, machine) = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
            "aarch64" => ("vendor/arm64/LibRaw-0.22.3", 0xaa64),
            "x86_64" => ("vendor/LibRaw-0.22.3", 0x8664),
            arch => panic!("Unsupported Windows architecture: {arch}"),
        };
        let base = PathBuf::from(env::var_os("LIBRAW_DIR").unwrap_or_else(|| default.into()))
            .canonicalize()
            .expect("Run setup.ps1 first");
        let src = base.join("bin/libraw.dll");
        let bytes = fs::read(&src).expect("Run setup.ps1 first");
        let pe = u32::from_le_bytes(bytes[60..64].try_into().unwrap()) as usize;
        assert_eq!(&bytes[pe..pe + 4], b"PE\0\0");
        assert_eq!(
            u16::from_le_bytes(bytes[pe + 4..pe + 6].try_into().unwrap()),
            machine,
            "LibRaw DLL architecture does not match Cargo target. Run setup.ps1 -Arch x64 or -Arch arm64."
        );
        shim.include(base.to_string_lossy().trim_start_matches(r"\\?\"));
        println!("cargo:rerun-if-env-changed=LIBRAW_DIR");
        println!("cargo:rerun-if-changed={}", base.display());
        println!(
            "cargo:rustc-link-search=native={}",
            base.join("lib").display()
        );
        println!("cargo:rustc-link-lib=dylib=libraw");
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        if env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc" {
            windows_resources(&out);
        }
        let dir = out
            .ancestors()
            .find(|p| p.file_name().is_some_and(|s| s == "build"))
            .unwrap()
            .parent()
            .unwrap();
        for dest in [dir.to_owned(), dir.join("deps")] {
            fs::create_dir_all(&dest).unwrap();
            let dll = dest.join("libraw.dll");
            if fs::read(&dll).ok().as_ref() != Some(&bytes) {
                fs::copy(&src, dll).unwrap();
            }
        }
    } else {
        println!("cargo:rustc-link-lib=raw");
    }
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "linux" {
        shim.file("src/scaled_linux.c");
        println!("cargo:rerun-if-changed=src/scaled_linux.c");
    }
    shim.compile("grainstride_metadata");
    // GNU ld with --as-needed needs the referencing objects before libjpeg.
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "linux" {
        println!("cargo:rustc-link-lib=jpeg");
    }
}

fn windows_resources(out: &std::path::Path) {
    for file in ["assets/windows.rc", "assets/fastbridge.ico"] {
        println!("cargo:rerun-if-changed={file}");
    }
    println!("cargo:rerun-if-env-changed=RC");
    let compiler = env::var_os("RC")
        .map(PathBuf::from)
        .or_else(|| {
            let kits = PathBuf::from(env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
            let arch = if env::consts::ARCH == "aarch64" {
                "arm64"
            } else {
                "x64"
            };
            fs::read_dir(kits)
                .ok()?
                .flatten()
                .map(|d| d.path().join(arch).join("rc.exe"))
                .filter(|p| p.is_file())
                .max()
        })
        .unwrap_or_else(|| "rc.exe".into());
    let res = out.join("fastbridge.res");
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let rc = fs::read_to_string("assets/windows.rc")
        .unwrap()
        .replace("FILE_VERSION", &format!("{},0", version.replace('.', ",")))
        .replace("APP_VERSION", &version);
    let source = out.join("windows.rc");
    fs::write(&source, rc).unwrap();
    assert!(
        std::process::Command::new(compiler)
            .args(["/nologo", "/fo"])
            .arg(&res)
            .arg(&source)
            .status()
            .expect("Install the Windows SDK or set RC")
            .success()
    );
    println!("cargo:rustc-link-arg-bins={}", res.display());
}
