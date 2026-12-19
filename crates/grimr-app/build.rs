//! Embeds the Forge Mono Windows application icon and version metadata via `rc.exe`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../assets/grimr.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico_path = manifest_dir.join("../../assets/grimr.ico");
    if !ico_path.is_file() {
        println!(
            "cargo:warning=Windows icon not found at {}, skipping resource embedding",
            ico_path.display()
        );
        return;
    }

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=rc.exe not found on PATH or Windows SDK, skipping icon embedding");
        return;
    };

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_path = out_dir.join("grimr.rc");
    let res_path = out_dir.join("grimr.res");

    let ico_escaped = ico_path
        .canonicalize()
        .unwrap_or(ico_path)
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");

    let rc_content = format!(
        r#"1 ICON "{ico_escaped}"

1 VERSIONINFO
FILEVERSION 0,1,0,0
PRODUCTVERSION 0,1,0,0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "FileDescription", "Grimr - Forge Mono\0"
            VALUE "ProductName", "Grimr\0"
            VALUE "FileVersion", "0.1.0\0"
            VALUE "ProductVersion", "0.1.0\0"
            VALUE "OriginalFilename", "grimr.exe\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );

    fs::write(&rc_path, rc_content).expect("write grimr.rc");

    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res_path)
        .arg(&rc_path)
        .status()
        .expect("failed to execute rc.exe");

    assert!(
        status.success(),
        "rc.exe failed with status {status} while compiling {}",
        rc_path.display()
    );

    println!("cargo:rustc-link-arg-bin=grimr={}", res_path.display());
}

fn find_rc_exe() -> Option<PathBuf> {
    if Command::new("rc.exe").arg("/?").output().is_ok() {
        return Some(PathBuf::from("rc.exe"));
    }

    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("x86") => "x86",
        Ok("aarch64") => "arm64",
        _ => "x64",
    };

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut candidates: Vec<PathBuf> = fs::read_dir(kits_bin)
        .ok()?
        .filter_map(|entry| {
            let path = entry.ok()?.path().join(arch).join("rc.exe");
            path.is_file().then_some(path)
        })
        .collect();
    candidates.sort();
    candidates.pop()
}
