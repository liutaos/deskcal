use std::{env, path::PathBuf, process::Command};

fn find_rc() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(kits) = env::var("WindowsSdkDir") {
        let p = PathBuf::from(kits).join("bin");
        if let Ok(versions) = std::fs::read_dir(&p) {
            for v in versions.flatten() {
                let exe = v.path().join("x64").join("rc.exe");
                if exe.exists() {
                    candidates.push(exe);
                }
            }
        }
    }
    let base = PathBuf::from(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(versions) = std::fs::read_dir(&base) {
        for v in versions.flatten() {
            let exe = v.path().join("x64").join("rc.exe");
            if exe.exists() {
                candidates.push(exe);
            }
        }
    }
    candidates.sort();
    candidates.pop()
}

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    println!("cargo:rerun-if-changed=assets/icon.rc");
    println!("cargo:rerun-if-changed=build.rs");

    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let rc_file = manifest.join("assets").join("icon.rc");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap()).join("deskcal.res");

    let Some(rc) = find_rc() else {
        println!("cargo:warning=Windows SDK rc.exe not found, skipping icon resource");
        return;
    };
    let status = Command::new(rc)
        .args(["/nologo", "/fo"])
        .arg(&out)
        .arg(&rc_file)
        .current_dir(&manifest)
        .status()
        .expect("failed to run rc.exe");
    assert!(status.success(), "rc.exe failed with {status}");
    println!("cargo:rustc-link-arg={}", out.display());
}
