use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    println!("cargo:rerun-if-changed=native/main.swift");
    println!("cargo:rerun-if-changed=native/AppIcon.swift");
    println!("cargo:rerun-if-changed=native/IdleGate.swift");
    println!("cargo:rerun-if-changed=native/Presentation.swift");
    println!("cargo:rerun-if-changed=native/capture/main.swift");
    println!("cargo:rerun-if-changed=native/capture/Info.plist");
    for path in [
        "src/platform/macos/transcriber/helper/src",
        "src/platform/macos/transcriber/helper/Cargo.toml",
        "src/platform/macos/transcriber/helper/Cargo.lock",
        "src/platform/macos/transcriber/helper/build.rs",
        "src/platform/macos/transcriber/helper/Info.plist",
        "src/platform/macos/transcriber/helper/sandbox.entitlements",
        "helpers/wire/src",
        "helpers/wire/Cargo.toml",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }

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

        model_helper(&target, &binaries, architecture == "arm64");
    }

    // App commands are allowed per window through capabilities, not for every window.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["dispatch"])),
    )
    .expect("Could not run the Tauri build");
}

/// The model helper of Meetings (`src/platform/macos/transcriber/helper`): Whisper and the voice models in a sandbox with no network.
/// It builds with its own cargo run, because it carries whisper.cpp and sherpa-onnx and needs macOS 14.2. The sandbox
/// entitlement and the identifier are set with `codesign`, as `poc/meetings/p4-helper` did, so a test or `cargo run` finds
/// a helper that is already sandboxed. Meetings runs on Apple silicon only: Intel gets a stub, so the bundle has the file.
/// Tauri signs the helper again when it bundles, which drops the entitlement: the release step signs it with
/// `src/platform/macos/transcriber/helper/sandbox.entitlements` after the bundle (see the build log of S3), and the app refuses
/// a helper that is not sandboxed.
fn model_helper(target: &str, binaries: &Path, apple_silicon: bool) {
    let helper = binaries.join(format!("meetings-models-{target}"));
    if apple_silicon {
        let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        cargo.args(["build", "--release", "--manifest-path", "src/platform/macos/transcriber/helper/Cargo.toml"]);
        // The helper is its own build: nothing of the app's build reaches it.
        for name in env::vars_os().filter_map(|(name, _)| name.into_string().ok()) {
            let own = (name.starts_with("CARGO_") && name != "CARGO_HOME")
                || [
                    "RUSTFLAGS", "RUSTC", "RUSTC_WRAPPER", "RUSTC_WORKSPACE_WRAPPER", "RUSTDOC", "TARGET", "HOST", "OUT_DIR", "PROFILE", "OPT_LEVEL",
                    "DEBUG", "NUM_JOBS", "MACOSX_DEPLOYMENT_TARGET",
                ]
                .contains(&name.as_str());
            if own {
                cargo.env_remove(name);
            }
        }
        assert!(cargo.status().expect("Could not run cargo").success(), "Could not build the Meetings model helper");
        fs::copy("src/platform/macos/transcriber/helper/target/release/meetings-models", &helper).expect("Could not copy the Meetings model helper");
        let status = Command::new("codesign")
            .args(["--force", "--sign", "-", "-i", "com.rendis.lazyworker.models", "--entitlements", "src/platform/macos/transcriber/helper/sandbox.entitlements"])
            .arg(&helper)
            .status()
            .expect("Could not run codesign");
        assert!(status.success(), "Could not sign the Meetings model helper");
    } else {
        let mut compiler = Command::new("cc")
            .args(["-x", "c", "-arch", "x86_64", "-", "-o"])
            .arg(&helper)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("Could not run cc");
        std::io::Write::write_all(compiler.stdin.as_mut().expect("cc input"), b"int main(void) { return 1; }\n").expect("Could not write the stub");
        assert!(compiler.wait().expect("cc").success(), "Could not build the Meetings model helper stub");
    }
    let absolute = fs::canonicalize(&helper).expect("The Meetings model helper is not there");
    println!("cargo:rustc-env=MEETINGS_MODELS_HELPER={}", absolute.display());
}
