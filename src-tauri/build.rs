use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

/// A text of the configuration of this build: the one of the file, or the one that `tauri build --config` gives instead.
fn configured(pointer: &str) -> String {
    let of = |text: &str| serde_json::from_str::<serde_json::Value>(text).ok()?.pointer(pointer)?.as_str().map(str::to_owned);
    env::var("TAURI_CONFIG")
        .ok()
        .and_then(|merged| of(&merged))
        .or_else(|| of(&fs::read_to_string("tauri.conf.json").ok()?))
        .unwrap_or_else(|| panic!("tauri.conf.json has no {pointer}"))
}

fn main() {
    println!("cargo:rerun-if-env-changed=TAURI_CONFIG");
    println!("cargo:rustc-env=LAZY_WORKER_IDENTIFIER={}", configured("/identifier"));
    println!("cargo:rustc-env=LAZY_WORKER_UPDATER_KEY={}", configured("/plugins/updater/pubkey"));
    println!("cargo:rerun-if-changed=native/main.swift");
    println!("cargo:rerun-if-changed=native/AppIcon.swift");
    println!("cargo:rerun-if-changed=native/IdleGate.swift");
    println!("cargo:rerun-if-changed=native/Posted.swift");
    println!("cargo:rerun-if-changed=native/Presentation.swift");
    println!("cargo:rerun-if-changed=native/SettingsGuide.swift");
    println!("cargo:rerun-if-changed=native/capture/main.swift");
    println!("cargo:rerun-if-changed=native/capture/Screen.swift");
    println!("cargo:rerun-if-changed=native/capture/Classify.swift");
    println!("cargo:rerun-if-changed=native/capture/Info.plist");
    println!("cargo:rerun-if-changed=native/mirror");
    for path in [
        "src/platform/unix/helpers/models/src",
        "src/platform/unix/helpers/models/Cargo.toml",
        "src/platform/unix/helpers/models/Cargo.lock",
        "src/platform/unix/helpers/models/build.rs",
        "src/platform/unix/helpers/models/cohere-fds.patch",
        "src/platform/unix/helpers/models/Info.plist",
        "src/platform/unix/helpers/models/sandbox.entitlements",
        "src/platform/unix/helpers/llm/src",
        "src/platform/unix/helpers/llm/Cargo.toml",
        "src/platform/unix/helpers/llm/Cargo.lock",
        "src/platform/unix/helpers/llm/build.rs",
        "src/platform/unix/helpers/llm/Info.plist",
        "src/platform/unix/helpers/llm/sandbox.entitlements",
        "src/platform/linux/speakers/helper/src",
        "src/platform/linux/speakers/helper/Cargo.toml",
        "src/platform/linux/speakers/helper/Cargo.lock",
        "src/platform/linux/speakers/helper/stretches.patch",
        "src/platform/macos/speakers/helper/Sources",
        "src/platform/macos/speakers/helper/Package.swift",
        "src/platform/macos/speakers/helper/Info.plist",
        "src/platform/macos/speakers/helper/sandbox.entitlements",
        "helpers/wire/src",
        "src/platform/unix/helpers/confined/src",
        "src/platform/unix/helpers/confined/Cargo.toml",
        "helpers/wire/Cargo.toml",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }

    let macos = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos");
    let target = env::var("TARGET").expect("Cargo target not set");
    if macos && !reuse_macos_helpers(&target) {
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
                "native/Posted.swift",
                "native/Presentation.swift",
                "native/SettingsGuide.swift",
                "-o",
            ])
            .arg(binaries.join(format!("activity-helper-{target}")))
            .status()
            .expect("Could not run swiftc");
        assert!(
            status.success(),
            "Could not compile the macOS activity helper"
        );

        // The capture helper of Meetings is its own program: the process tap and the window capture need macOS 14.2, and the app and the
        // activity helper keep 12.0. Its Info.plist holds the words macOS shows when it asks for the microphone.
        let capture_target = format!("{architecture}-apple-macosx{MEETINGS_MINIMUM}");
        let status = Command::new("xcrun")
            .args(["swiftc", "-O", "-target", &capture_target])
            .arg("-module-cache-path")
            .arg(PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output not set")).join("swift-module-cache"))
            .args([
                "native/capture/main.swift",
                "native/capture/Screen.swift",
                "native/capture/Classify.swift",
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

        // The mirror helper shares one application and shows one that another device shares. It keeps the 12.0 target of the
        // app and guards what needs a later system at run time. Its header declares the display it gives the application.
        let status = Command::new("xcrun")
            .args(["swiftc", "-O", "-target", &deployment_target])
            .arg("-module-cache-path")
            .arg(PathBuf::from(env::var_os("OUT_DIR").expect("Cargo output not set")).join("swift-module-cache"))
            .args([
                "-import-objc-header",
                "native/mirror/VirtualDisplay.h",
                "native/mirror/main.swift",
                "native/Posted.swift",
                "native/mirror/Support.swift",
                "native/mirror/Wire.swift",
                "native/mirror/Displays.swift",
                "native/mirror/VirtualScreen.swift",
                "native/mirror/Host.swift",
                "native/mirror/Input.swift",
                "native/mirror/View.swift",
                "-Xlinker",
                "-sectcreate",
                "-Xlinker",
                "__TEXT",
                "-Xlinker",
                "__info_plist",
                "-Xlinker",
                "native/mirror/Info.plist",
                "-o",
            ])
            .arg(binaries.join(format!("app-mirror-helper-{target}")))
            .status()
            .expect("Could not run swiftc");
        assert!(status.success(), "Could not compile the macOS app mirror helper");

        let apple_silicon = architecture == "arm64";
        sandboxed_helper(&Helper {
            folder: "src/platform/unix/helpers/models",
            program: "meetings-models",
            identifier: "com.rendis.lazyworker.models",
            archive: Some(&SHERPA_ARCHIVE),
        }, &target, &binaries, apple_silicon);
        sandboxed_helper(&Helper {
            folder: "src/platform/unix/helpers/llm",
            program: "meetings-llm",
            identifier: "com.rendis.lazyworker.llm",
            archive: None,
        }, &target, &binaries, apple_silicon);
        speakers_helper(&target, &binaries, apple_silicon);
    }
    if macos {
        for (program, variable) in [
            ("meetings-models", "MEETINGS_MODELS_HELPER"),
            ("meetings-llm", "MEETINGS_LLM_HELPER"),
            ("meetings-speakers", "MEETINGS_SPEAKERS_HELPER"),
        ] {
            let path = fs::canonicalize(format!("binaries/{program}-{target}")).expect("A Meetings helper is not there");
            println!("cargo:rustc-env={variable}={}", path.display());
        }
    }

    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        let sherpa = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
            Ok("x86_64") => &SHERPA_LINUX_X64,
            Ok("aarch64") => &SHERPA_LINUX_ARM64,
            _ => panic!("Unsupported Linux architecture"),
        };
        // The package takes them from here (`tauri.linux.conf.json`). They confine themselves (`src/platform/unix/helpers/confined`).
        let binaries = PathBuf::from("binaries/linux");
        fs::create_dir_all(&binaries).expect("Could not create the helper folder");
        vendor_speakrs();
        for (folder, program, variable, archive) in [
            ("src/platform/unix/helpers/models", "meetings-models", "MEETINGS_MODELS_HELPER", Some(sherpa)),
            ("src/platform/unix/helpers/llm", "meetings-llm", "MEETINGS_LLM_HELPER", None),
            (SPEAKRS_HELPER, "meetings-speakers", "MEETINGS_SPEAKERS_HELPER", None),
        ] {
            let mut cargo = helper_build(folder);
            // The package runs on other devices than this one: ggml may not take what only this processor has. On x86 both
            // use AVX2, which `MeetingSupport` asks for.
            cargo.env("GGML_NATIVE", "OFF");
            if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
                cargo.env("RUSTFLAGS", "-C target-cpu=x86-64-v3");
            }
            if let Some(archive) = archive {
                cargo.env("SHERPA_ONNX_ARCHIVE_DIR", pinned_sherpa(folder, archive));
            }
            assert!(cargo.status().expect("Could not run cargo").success(), "Could not build a Meetings helper");
            let helper = binaries.join(program);
            // A helper that runs keeps its file, so the new one takes its name.
            let _ = fs::remove_file(&helper);
            fs::copy(format!("{folder}/target/release/{program}"), &helper).expect("Could not copy a Meetings helper");
            println!("cargo:rustc-env={variable}={}", fs::canonicalize(&helper).expect("A Meetings helper is not there").display());
        }
    }

    // App commands are allowed per window through capabilities, not for every window.
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["dispatch"])),
    )
    .expect("Could not run the Tauri build");
}

/// Check sets this only after an exact cache hit or a successful Clippy build in the same checkout.
fn reuse_macos_helpers(target: &str) -> bool {
    println!("cargo:rerun-if-env-changed=LW_CI_MACOS_HELPERS");
    if env::var("PROFILE").as_deref() != Ok("debug")
        || env::var("GITHUB_ACTIONS").as_deref() != Ok("true")
        || env::var("LW_CI_MACOS_HELPERS").as_deref() != Ok("1")
    {
        return false;
    }
    let config: serde_json::Value = serde_json::from_str(include_str!("tauri.macos.conf.json")).expect("Invalid macOS configuration");
    config["bundle"]["externalBin"].as_array().is_some_and(|bins| {
        !bins.is_empty() && bins.iter().all(|bin| bin.as_str().is_some_and(|name| Path::new(&format!("{name}-{target}")).is_file()))
    })
}

/// The macOS that the Meetings helpers need.
const MEETINGS_MINIMUM: &str = "14.2";

/// A helper of Meetings that runs models in a sandbox with no network: the model helper (Whisper and the voice models,
/// `src/platform/unix/helpers/models`) and the local engine (Gemma through llama.cpp, `src/platform/unix/helpers/llm`).
/// Each builds with its own cargo run, because it carries its own copy of ggml and needs macOS 14.2. The sandbox
/// entitlement and the identifier are set with `codesign`, as `poc/meetings/p4-helper` did, so a test or `cargo run` finds
/// a helper that is already sandboxed. Meetings runs on Apple silicon only: Intel gets a stub, so the bundle has the file.
/// Tauri signs the helper again when it bundles, which drops the entitlement: the release step signs it with
/// `<folder>/sandbox.entitlements` after the bundle (see the build log of S3), and the app refuses a helper that is not
/// sandboxed.
struct Helper {
    folder: &'static str,
    program: &'static str,
    identifier: &'static str,
    /// A prebuilt archive that the helper links into the signed binary.
    archive: Option<&'static Archive>,
}

/// A download that a helper links, pinned by size and SHA-256.
struct Archive {
    name: &'static str,
    url: &'static str,
    size: u64,
    sha256: &'static str,
}

/// The static libraries of sherpa-onnx (with onnxruntime) that `sherpa-onnx-sys` 2.0.3 links into the model helper. Its
/// build script downloads them and checks nothing, so the app downloads and checks this file and hands it over through
/// `SHERPA_ONNX_ARCHIVE_DIR`, the crate's documented offline switch. Raise it together with the `sherpa-onnx` version of
/// the helper: the name carries the version, so another version finds no file and the build stops. The hash is the one
/// that GitHub reports for the release asset (`gh api repos/k2-fsa/sherpa-onnx/releases/tags/v2.0.3`).
const SHERPA_ARCHIVE: Archive = Archive {
    name: "sherpa-onnx-v2.0.3-osx-arm64-static-lib.tar.bz2",
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/sherpa-onnx-v2.0.3-osx-arm64-static-lib.tar.bz2",
    size: 22_092_534,
    sha256: "c86468ad8f79b679550f0865cc1a67747f58b8cc8780623ed7d8367fd4b541a3",
};

const SHERPA_LINUX_X64: Archive = Archive {
    name: "sherpa-onnx-v2.0.3-linux-x64-static-lib.tar.bz2",
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/sherpa-onnx-v2.0.3-linux-x64-static-lib.tar.bz2",
    size: 24_301_893,
    sha256: "f927e695d29b8c7ea3fda97eed215204b210fd57f9faf990a93377bac098ad57",
};

const SHERPA_LINUX_ARM64: Archive = Archive {
    name: "sherpa-onnx-v2.0.3-linux-aarch64-static-lib.tar.bz2",
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/sherpa-onnx-v2.0.3-linux-aarch64-static-lib.tar.bz2",
    size: 22_735_595,
    sha256: "11f9860fd4dc18af397a493ee9bcb88d18c6ba1b235fb3041ec1a3ef6522364b",
};

// MIT-licensed Metal implementation of Cohere Transcribe 2, linked only into the sandboxed transcriber.
const COHERE_SOURCE: Archive = Archive {
    name: "cohere-asr-41d2e04e.tar.gz",
    url: "https://codeload.github.com/antirez/cohere-asr.c/tar.gz/41d2e04e75ed663a369b477e06eda7d29012f14f",
    size: 61_937,
    sha256: "69ee2dd0fe341459e20a01d03bb74ab28a7bfaa254bb1ada031359a4b948ca88",
};

/// The voices of Meetings on Linux, and the crate it runs them with (Apache-2.0), as crates.io publishes it.
const SPEAKRS_HELPER: &str = "src/platform/linux/speakers/helper";
const SPEAKRS: Archive = Archive {
    name: "speakrs-0.8.1.crate",
    url: "https://static.crates.io/crates/speakrs/speakrs-0.8.1.crate",
    size: 567_321,
    sha256: "0db077f782686a799f8364b1e73ada240a5021257e0ec137f01b6f0be2c7dac8",
};

/// Puts the checked source of speakrs, with our patch, where the helper's manifest looks for it.
fn vendor_speakrs() {
    let archive = verified_archive(SPEAKRS_HELPER, &SPEAKRS);
    let patch = fs::canonicalize(format!("{SPEAKRS_HELPER}/stretches.patch")).expect("The patch of speakrs is not there");
    let vendor = Path::new(SPEAKRS_HELPER).join("target/vendor");
    let marker = vendor.join("speakrs.pinned");
    let wanted = format!("{} {}", SPEAKRS.sha256, sha256(&patch).expect("Could not read the patch of speakrs"));
    if fs::read_to_string(&marker).ok().as_deref() == Some(&wanted) {
        return;
    }
    let _ = fs::remove_dir_all(&vendor);
    fs::create_dir_all(&vendor).expect("Could not create the vendor folder");
    let status = Command::new("tar").arg("-xzf").arg(archive).arg("-C").arg(&vendor).status().expect("Could not run tar");
    assert!(status.success(), "Could not unpack speakrs");
    let status = Command::new("patch").current_dir(vendor.join("speakrs-0.8.1")).args(["-p1", "-i"]).arg(patch).status().expect("Could not run patch");
    assert!(status.success(), "Could not patch speakrs");
    fs::write(marker, wanted).expect("Could not write the marker");
}

/// The SHA-256 of a file, from the system tool.
fn sha256(path: &Path) -> Option<String> {
    let (tool, arguments): (_, &[&str]) = if cfg!(target_os = "linux") { ("sha256sum", &[]) } else { ("shasum", &["-a", "256"]) };
    let output = Command::new(tool).args(arguments).arg(path).output().ok().filter(|output| output.status.success())?;
    String::from_utf8(output.stdout).ok()?.split_whitespace().next().map(str::to_owned)
}

/// A file that matches stays. A new HTTPS download must match before anything can use it.
fn verified_archive(folder: &str, archive: &Archive) -> PathBuf {
    let matches = |path: &Path| fs::metadata(path).is_ok_and(|meta| meta.len() == archive.size) && sha256(path).as_deref() == Some(archive.sha256);
    let dir = Path::new(folder).join("target/pinned-archives");
    fs::create_dir_all(&dir).expect("Could not create the archive folder");
    let path = dir.join(archive.name);
    if !matches(&path) {
        let part = path.with_extension("part");
        let _ = fs::remove_file(&part);
        let status = Command::new("curl")
            .args(["--proto", "=https", "--tlsv1.2", "--fail", "--location", "--silent", "--show-error", "--retry", "3", "--output"])
            .arg(&part)
            .arg(archive.url)
            .status()
            .expect("Could not run curl");
        assert!(status.success(), "Could not download {}", archive.url);
        if !matches(&part) {
            let _ = fs::remove_file(&part);
            panic!("{} does not match its pinned size and SHA-256. It is not linked.", archive.name);
        }
        fs::rename(&part, &path).expect("Could not keep the checked archive");
    }
    fs::canonicalize(path).expect("The checked archive is not there")
}

/// Remove a copy that sherpa-onnx may have unpacked from an earlier, unchecked download.
fn pinned_sherpa(folder: &str, archive: &Archive) -> PathBuf {
    let path = verified_archive(folder, archive);
    let unpacked = Path::new(folder).join("target/sherpa-onnx-prebuilt");
    let marker = unpacked.join(".pinned-sha256");
    if fs::read_to_string(&marker).ok().as_deref().map(str::trim) != Some(archive.sha256) {
        let _ = fs::remove_dir_all(&unpacked);
        fs::create_dir_all(&unpacked).expect("Could not create the unpacking folder");
        fs::write(&marker, archive.sha256).expect("Could not write the marker");
    }
    path.parent().expect("The archive folder is not there").to_path_buf()
}

/// FluidAudio, the Swift package of the speakers helper: a release tag and the commit it must point at. git checks the
/// commit, so the source is the one that was read. Its manifest names one prebuilt binary (the NeMo text engine, which
/// the `Diarizer` trait leaves out but SwiftPM still fetches, and SwiftPM's download stalls on this machine): curl
/// downloads it, the checksum that the manifest itself gives checks it, and the manifest is pointed at the local copy.
struct SwiftPackage {
    url: &'static str,
    tag: &'static str,
    commit: &'static str,
    binary_url: &'static str,
    binary_sha256: &'static str,
    binary_name: &'static str,
}

const FLUIDAUDIO: SwiftPackage = SwiftPackage {
    url: "https://github.com/FluidInference/FluidAudio.git",
    tag: "v0.18.5",
    commit: "84f3724aa6fd7b53cb90360270acdf0276665fb4",
    binary_url: "https://github.com/FluidInference/text-processing-rs/releases/download/v0.3.4/NemoTextProcessing.xcframework.zip",
    binary_sha256: "fdfebc5ce0938624435aa217d5425394f0b946cc0dd47bd01b66917e671be851",
    binary_name: "NemoTextProcessing.xcframework",
};

/// Puts FluidAudio at its pinned commit in `<folder>/.build/vendor/FluidAudio`, ready for a build that fetches nothing.
fn vendor_swift_package(folder: &str, package: &SwiftPackage) {
    let vendor = Path::new(folder).join(".build/vendor");
    let target = vendor.join("FluidAudio");
    let marker = vendor.join("FluidAudio.pinned");
    if fs::read_to_string(&marker).ok().as_deref().map(str::trim) == Some(package.commit) && target.is_dir() {
        return;
    }
    let _ = fs::remove_dir_all(&target);
    let _ = fs::remove_file(&marker);
    fs::create_dir_all(&vendor).expect("Could not create the vendor folder");
    let status = Command::new("git")
        .args(["clone", "--quiet", "--depth", "1", "--branch", package.tag, "--config", "advice.detachedHead=false", package.url])
        .arg(&target)
        .status()
        .expect("Could not run git");
    assert!(status.success(), "Could not fetch {} {}", package.url, package.tag);
    let head = Command::new("git").arg("-C").arg(&target).args(["rev-parse", "HEAD"]).output().expect("Could not run git");
    let head = String::from_utf8_lossy(&head.stdout).trim().to_owned();
    if head != package.commit {
        let _ = fs::remove_dir_all(&target);
        panic!("{} {} is at {head}, not the pinned {}. It is not built.", package.url, package.tag, package.commit);
    }
    let zip = vendor.join(format!("{}.zip", package.binary_name));
    if sha256(&zip).as_deref() != Some(package.binary_sha256) {
        let status = Command::new("curl")
            .args(["--proto", "=https", "--tlsv1.2", "--fail", "--location", "--silent", "--show-error", "--retry", "3", "--output"])
            .arg(&zip)
            .arg(package.binary_url)
            .status()
            .expect("Could not run curl");
        assert!(status.success(), "Could not download {}", package.binary_url);
        if sha256(&zip).as_deref() != Some(package.binary_sha256) {
            let _ = fs::remove_file(&zip);
            panic!("{} does not match the checksum of its manifest. It is not used.", package.binary_url);
        }
    }
    let status = Command::new("ditto").args(["-x", "-k"]).arg(&zip).arg(&target).status().expect("Could not run ditto");
    assert!(status.success(), "Could not unpack {}", package.binary_name);
    // Each manifest names the binary by its address and checksum; the local copy takes their place.
    for manifest in ["Package.swift", "Package@swift-6.2.swift"] {
        let path = target.join(manifest);
        let Ok(text) = fs::read_to_string(&path) else { continue };
        let at = text.find(package.binary_url).unwrap_or_else(|| panic!("{manifest} of FluidAudio no longer names {}", package.binary_url));
        let start = text[..at].rfind("url:").expect("The binary target has no url");
        let checksum = text[at..].find(package.binary_sha256).map(|offset| at + offset + package.binary_sha256.len() + 1).expect("The binary target has another checksum");
        let patched = format!("{}path: \"{}\"{}", &text[..start], package.binary_name, &text[checksum..]);
        fs::write(&path, patched).expect("Could not point the manifest at the local binary");
    }
    fs::write(&marker, package.commit).expect("Could not write the marker");
}

/// The speakers helper (`src/platform/macos/speakers/helper`): a Swift program on FluidAudio, built by SwiftPM from the
/// vendored package and signed with the sandbox as the other Meetings helpers are. Intel gets a stub.
fn speakers_helper(target: &str, binaries: &Path, apple_silicon: bool) {
    let folder = "src/platform/macos/speakers/helper";
    let program = "meetings-speakers";
    let helper = binaries.join(format!("{program}-{target}"));
    if apple_silicon {
        vendor_swift_package(folder, &FLUIDAUDIO);
        let mut swift = Command::new("xcrun");
        swift.args(["swift", "build", "-c", "release", "--arch", "arm64", "--package-path", folder]);
        if let Some(jobs) = env::var_os("NUM_JOBS") {
            swift.arg("--jobs").arg(jobs);
        }
        for name in ["MACOSX_DEPLOYMENT_TARGET", "SDKROOT", "RUSTFLAGS", "CC", "CXX", "CFLAGS", "CXXFLAGS", "LDFLAGS"] {
            swift.env_remove(name);
        }
        assert!(swift.status().expect("Could not run swift build").success(), "Could not build the speakers helper");
        fs::copy(format!("{folder}/.build/release/{program}"), &helper).expect("Could not copy the speakers helper");
        let status = Command::new("codesign")
            .args(["--force", "--sign", "-", "-i", "com.rendis.lazyworker.speakers.dev", "--entitlements"])
            .arg(format!("{folder}/sandbox.entitlements"))
            .arg(&helper)
            .status()
            .expect("Could not run codesign");
        assert!(status.success(), "Could not sign the speakers helper");
    } else {
        let mut compiler = Command::new("cc")
            .args(["-x", "c", "-arch", "x86_64", "-mmacosx-version-min=14.2", "-", "-o"])
            .arg(&helper)
            .arg(format!("-Wl,-sectcreate,__TEXT,__info_plist,{folder}/Info.plist"))
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("Could not run cc");
        std::io::Write::write_all(compiler.stdin.as_mut().expect("cc input"), b"int main(void) { return 1; }\n").expect("Could not write the stub");
        assert!(compiler.wait().expect("cc").success(), "Could not build the speakers helper stub");
    }
}

/// The helper builds independently but respects the job limit of the parent build.
fn helper_build(folder: &str) -> Command {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.args(["build", "--locked", "--release", "--manifest-path", &format!("{folder}/Cargo.toml")]);
    if let Some(jobs) = env::var_os("NUM_JOBS") {
        cargo.arg("--jobs").arg(jobs);
    }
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
    // Libraries that a dependency downloads come from a checked file, never from a download that nothing verifies.
    cargo.env_remove("SHERPA_ONNX_LIB_DIR");
    cargo
}

fn sandboxed_helper(spec: &Helper, target: &str, binaries: &Path, apple_silicon: bool) {
    let folder = spec.folder;
    let helper = binaries.join(format!("{}-{target}", spec.program));
    if apple_silicon {
        let mut cargo = helper_build(folder);
        // Cargo reads `.cargo/config.toml` from the folder it runs in (this one, so the repository's, which says 12.0), not
        // from the helper's own folder. The deployment target of rustc and of the C and C++ builds (`cc`) is set here, so the
        // helper is built for macOS 14.2 whatever the files above it say.
        cargo.env("MACOSX_DEPLOYMENT_TARGET", MEETINGS_MINIMUM);
        cargo.env_remove("LAZY_WORKER_COHERE_SOURCE");
        if let Some(archive) = spec.archive {
            cargo.env("SHERPA_ONNX_ARCHIVE_DIR", pinned_sherpa(folder, archive));
            cargo.env("LAZY_WORKER_COHERE_SOURCE", verified_archive(folder, &COHERE_SOURCE));
        }
        assert!(cargo.status().expect("Could not run cargo").success(), "Could not build a Meetings helper");
        fs::copy(format!("{folder}/target/release/{}", spec.program), &helper).expect("Could not copy a Meetings helper");
        // A local copy signs with its own identifier (`.dev`): macOS binds the sandbox's data folder to the signature of the
        // copy that made it, and asks the person ("differs from previously opened versions") when another copy of the same
        // identifier opens it. The release signs the plain identifier again (`scripts/sign-helpers.mjs`).
        let identifier = format!("{}.dev", spec.identifier);
        let status = Command::new("codesign")
            .args(["--force", "--sign", "-", "-i", &identifier, "--entitlements"])
            .arg(format!("{folder}/sandbox.entitlements"))
            .arg(&helper)
            .status()
            .expect("Could not run codesign");
        assert!(status.success(), "Could not sign a Meetings helper");
    } else {
        let mut compiler = Command::new("cc")
            .args(["-x", "c", "-arch", "x86_64", "-mmacosx-version-min=14.2", "-", "-o"])
            .arg(&helper)
            // The stub keeps the identity of the helper: its Info.plist, as the real one embeds it.
            .arg(format!("-Wl,-sectcreate,__TEXT,__info_plist,{folder}/Info.plist"))
            .stdin(std::process::Stdio::piped())
            .spawn()
            .expect("Could not run cc");
        std::io::Write::write_all(compiler.stdin.as_mut().expect("cc input"), b"int main(void) { return 1; }\n").expect("Could not write the stub");
        assert!(compiler.wait().expect("cc").success(), "Could not build a Meetings helper stub");
    }
}
