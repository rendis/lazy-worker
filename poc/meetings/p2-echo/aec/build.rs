fn main() {
    // SpeexDSP from Homebrew, linked dynamically for this proof of concept only.
    println!("cargo:rustc-link-search=native=/opt/homebrew/opt/speexdsp/lib");
    println!("cargo:rustc-link-lib=dylib=speexdsp");
}
