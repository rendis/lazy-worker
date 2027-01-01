//! Compile the pinned TinyASR library, which finds the language that a person speaks. On macOS the App Sandbox also requires an embedded Info.plist.
use std::{env, fs, path::PathBuf, process::Command};

mod tinyasr;

// Build the upstream crate unchanged, using only files checked against this revision.
// The app's build stages them alongside the other pinned helper inputs.
fn build_tinyasr() {
    use sha2::{Digest, Sha256};
    use std::fmt::Write;
    println!("cargo:rerun-if-changed=tinyasr.rs");
    println!("cargo:rerun-if-env-changed=SHERPA_ONNX_ARCHIVE_DIR");
    let cache = PathBuf::from(env::var_os("SHERPA_ONNX_ARCHIVE_DIR").expect("Build the transcriber through the app to prepare TinyASR"));
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("build output"));
    let source = out.join("tinyasr");
    if source.exists() {
        fs::remove_dir_all(&source).expect("Could not clean TinyASR build directory");
    }
    fs::create_dir_all(source.join("src/lid")).expect("Could not create TinyASR build directory");
    for &(name, _, size, hash) in tinyasr::FILES {
        let path = cache.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("Cannot read {name}: {e}"));
        assert_eq!(bytes.len() as u64, size, "{name} size");
        let mut actual = String::with_capacity(64);
        for byte in Sha256::digest(&bytes) {
            write!(actual, "{byte:02x}").unwrap();
        }
        assert_eq!(actual, hash, "{name} SHA-256");
        fs::write(out.join(name), bytes).expect("Could not stage TinyASR source");
    }
    let status = Command::new(env::var_os("RUSTC").expect("rustc"))
        .args(["--crate-name=tinyasr", "--crate-type=rlib", "--edition=2024", "--cfg", "feature=\"std\"", "-O", "--target"])
        .arg(env::var_os("TARGET").expect("target"))
        .arg("--out-dir").arg(&source)
        .arg(source.join("src/lib.rs"))
        .status().expect("Could not run rustc for TinyASR");
    assert!(status.success(), "Could not compile TinyASR");
    println!("cargo:rustc-link-search=crate={}", source.display());
}

fn main() {
    build_tinyasr();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let plist = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir")).join("Info.plist");
        println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", plist.display());
        println!("cargo:rerun-if-changed=Info.plist");
        // ggml asks which macOS runs (`@available`). Rust links with no default libraries, so the one that answers is named here.
        let clang = Command::new("xcrun").args(["clang", "--print-resource-dir"]).output().expect("Could not run clang");
        let folder = String::from_utf8(clang.stdout).expect("clang resource folder");
        println!("cargo:rustc-link-search=native={}/lib/darwin", folder.trim());
        println!("cargo:rustc-link-arg-bins=-lclang_rt.osx");
    }
}
