use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=native/main.swift");
    println!("cargo:rerun-if-changed=native/AppIcon.swift");
    println!("cargo:rerun-if-changed=native/IdleGate.swift");
    println!("cargo:rerun-if-changed=native/Presentation.swift");
    println!("cargo:rerun-if-changed=native/capture/main.swift");
    println!("cargo:rerun-if-changed=native/capture/Info.plist");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        let target = env::var("TARGET").expect("Cargo target not set");
        let architecture = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("x86_64") => "x86_64",
            Ok("aarch64") => "arm64",
            _ => panic!("Unsupported macOS architecture"),
        };
        let binaries = PathBuf::from("binaries");
        fs::create_dir_all(&binaries).expect("Could not create the sidecar directory");
        let deployment_target = format!("{architecture}-apple-macosx12.0");
        let module_cache = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output not set"))
            .join("swift-module-cache");
        let status = Command::new("xcrun")
            .args(["swiftc", "-O", "-target", &deployment_target])
            .arg("-module-cache-path")
            .arg(module_cache)
            .args([
                "native/main.swift",
                "native/AppIcon.swift",
                "native/IdleGate.swift",
                "native/Presentation.swift",
                "-o",
            ])
            .arg(binaries.join(format!("activity-helper-{target}")))
            .status()
            .expect("Could not run swiftc");
        assert!(
            status.success(),
            "Could not compile the macOS activity helper"
        );

        // The capture helper of Meetings is its own program: the process tap needs macOS 14.2, and the app and the
        // activity helper keep 12.0. Its Info.plist holds the words macOS shows when it asks for the microphone.
        let capture_target = format!("{architecture}-apple-macosx14.2");
        let status = Command::new("xcrun")
            .args(["swiftc", "-O", "-target", &capture_target])
            .arg("-module-cache-path")
            .arg(PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output not set")).join("swift-module-cache"))
            .args([
                "native/capture/main.swift",
                "-Xlinker",
                "-sectcreate",
                "-Xlinker",
                "__TEXT",
                "-Xlinker",
                "__info_plist",
                "-Xlinker",
                "native/capture/Info.plist",
                "-o",
            ])
            .arg(binaries.join(format!("meeting-capture-helper-{target}")))
            .status()
            .expect("Could not run swiftc");
        assert!(status.success(), "Could not compile the macOS meeting capture helper");
    }

    // App commands are allowed per window through capabilities, not for every window.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["dispatch"])),
    )
    .expect("Could not run the Tauri build");
}
