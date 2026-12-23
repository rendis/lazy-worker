//! What the linker needs on macOS; a helper for Linux needs nothing here.
//! - ggml-metal asks `@available(macOS ...)` at run time. clang answers with `___isPlatformVersionAtLeast`, which lives in
//!   the clang runtime library, and rustc does not link it by itself.
//! - The App Sandbox refuses a program that has no `Info.plist`. A plain executable gets one in its `__TEXT,__info_plist`
//!   section, and `codesign -i` gives it the identifier that the plist names (`poc/meetings/p4-helper`).
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let output = Command::new("xcrun").args(["clang", "--print-resource-dir"]).output().expect("xcrun");
    let resource = String::from_utf8(output.stdout).expect("clang resource dir");
    println!("cargo:rustc-link-search=native={}/lib/darwin", resource.trim());
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let plist = manifest.join("Info.plist");
    println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", plist.display());
    println!("cargo:rerun-if-changed=Info.plist");
    println!("cargo:rerun-if-changed=cohere-fds.patch");
    println!("cargo:rerun-if-env-changed=LAZY_WORKER_COHERE_SOURCE");
    let archive = env::var_os("LAZY_WORKER_COHERE_SOURCE").expect("Build the transcriber through the app to verify the Cohere source");
    let source = PathBuf::from(env::var_os("OUT_DIR").expect("build output")).join("cohere");
    let _ = fs::remove_dir_all(&source);
    fs::create_dir_all(&source).expect("create the Cohere source directory");
    let status = Command::new("tar").args(["-xf"]).arg(archive).args(["--strip-components", "1", "-C"]).arg(&source).status().expect("tar");
    assert!(status.success(), "Could not extract the Cohere source");
    let status = Command::new("patch").current_dir(&source).args(["-p1", "-i"]).arg(manifest.join("cohere-fds.patch")).status().expect("patch");
    assert!(status.success(), "Could not add descriptor support to Cohere");
    let status = Command::new("make")
        .current_dir(&source)
        .args(["libcohere_asr_metal.a", "CFLAGS=-O3 -Wall -Wextra"])
        .status()
        .expect("make");
    assert!(status.success(), "Could not compile the Cohere Metal runtime");
    println!("cargo:rustc-link-search=native={}", source.display());
    println!("cargo:rustc-link-lib=static=cohere_asr_metal");
    println!("cargo:rustc-link-lib=framework=Foundation");
    println!("cargo:rustc-link-lib=framework=Metal");
}
