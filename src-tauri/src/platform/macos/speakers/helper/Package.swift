// swift-tools-version: 6.2
// The speakers helper of Meetings: FluidAudio's offline diarization. `src-tauri/build.rs` puts FluidAudio at the pinned
// commit of its release in `.build/vendor/FluidAudio` (git checks the commit, curl and the manifest's own checksum check
// the one binary it names, so SwiftPM fetches nothing). Only the `Diarizer` trait is on: the NeMo text engine and the TTS
// code are neither built nor linked. Raise the version in `build.rs` (`FLUIDAUDIO`), then run the speaker benchmark of
// the build log again.
import PackageDescription

let package = Package(
    name: "meetings-speakers",
    platforms: [.macOS("14.2")],
    dependencies: [
        .package(path: ".build/vendor/FluidAudio", traits: ["Diarizer"]),
    ],
    targets: [
        .executableTarget(
            name: "meetings-speakers",
            dependencies: [.product(name: "FluidAudio", package: "FluidAudio")],
            path: "Sources",
            linkerSettings: [.unsafeFlags(["-Xlinker", "-sectcreate", "-Xlinker", "__TEXT", "-Xlinker", "__info_plist", "-Xlinker", Context.packageDirectory + "/Info.plist"])]
        ),
    ]
)
