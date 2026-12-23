//! What the linker needs on macOS; a helper for Linux needs nothing here.
//! - ggml-metal asks `@available(macOS ...)` at run time. clang answers with `___isPlatformVersionAtLeast`, which lives in
//!   the clang runtime library, and rustc does not link it by itself.
//! - The App Sandbox refuses a program that has no `Info.plist`. A plain executable gets one in its `__TEXT,__info_plist`
//!   section, and `codesign -i` gives it the identifier that the plist names (`poc/meetings/p4-helper`).
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let output = std::process::Command::new("xcrun").args(["clang", "--print-resource-dir"]).output().expect("xcrun");
    let resource = String::from_utf8(output.stdout).expect("clang resource dir");
    println!("cargo:rustc-link-search=native={}/lib/darwin", resource.trim());
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
    let plist = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir")).join("Info.plist");
    println!("cargo:rustc-link-arg-bins=-Wl,-sectcreate,__TEXT,__info_plist,{}", plist.display());
    println!("cargo:rerun-if-changed=Info.plist");
}
