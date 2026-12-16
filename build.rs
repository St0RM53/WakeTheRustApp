//! Embed WakeTheRustApp.ico into the Windows exe as a resource, using
//! rc.exe from the Windows SDK when available. If no RC compiler is found
//! the build still succeeds — the app just keeps the default exe icon
//! (the runtime window/taskbar/tray icons come from the .ico directly).

use std::path::{Path, PathBuf};
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(rc) = std::env::var("RC_PATH") {
        let p = PathBuf::from(rc);
        if p.exists() {
            return Some(p);
        }
    }
    // Windows SDK: C:\Program Files (x86)\Windows Kits\10\bin\<version>\x64\rc.exe (newest first)
    let kits = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    if let Ok(entries) = std::fs::read_dir(kits) {
        let mut versions: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        versions.sort();
        for v in versions.iter().rev() {
            let candidate = v.join("x64").join("rc.exe");
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    // rustup llvm-tools: ~/.rustup/toolchains/*/lib/rustlib/*/bin/llvm-rc.exe
    if let Ok(home) = std::env::var("USERPROFILE") {
        let llvm_dir = Path::new(&home).join(".rustup/toolchains");
        if let Ok(toolchains) = std::fs::read_dir(&llvm_dir) {
            for tc in toolchains.flatten() {
                let bin = tc.path().join("lib/rustlib/x86_64-pc-windows-msvc/bin/llvm-rc.exe");
                if bin.exists() {
                    return Some(bin);
                }
            }
        }
    }
    None
}

fn main() {
    println!("cargo:rerun-if-changed=WakeTheRustApp.ico");
    println!("cargo:rerun-if-changed=app.rc");
    // Shown on the About page (strings::BUILD_DATE).
    println!("cargo:rustc-env=BUILD_DATE={}", chrono::Local::now().format("%Y-%m-%d"));
    if cfg!(not(windows)) {
        return;
    }
    let Some(rc) = find_rc() else {
        println!("cargo:warning=no rc.exe found; exe icon not embedded");
        return;
    };
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string());
    let out_dir = std::env::var("OUT_DIR").unwrap_or_else(|_| ".".to_string());
    let res_path = Path::new(&out_dir).join("app.res");
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(Path::new(&manifest_dir).join("app.rc"))
        .current_dir(&manifest_dir)
        .status();
    match status {
        Ok(s) if s.success() && res_path.exists() => {
            println!("cargo:rustc-link-arg={}", res_path.display());
        }
        other => {
            // rc.exe was found but failed: surface it as a build error
            // instead of silently shipping an exe without its icon.
            panic!("rc.exe failed ({other:?}); refusing to build without the exe icon");
        }
    }
}
