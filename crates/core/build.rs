//! On macOS, compiles the small library the music card loads (`mac/nowplaying.m`).

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=mac/nowplaying.m");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let library = PathBuf::from(env::var_os("OUT_DIR").expect("set by cargo")).join("media.dylib");
    // Apple's Perl, which loads it, is built as arm64e; x86_64 is for Intel Macs.
    let built = Command::new("clang")
        .args(["-arch", "arm64e", "-arch", "x86_64", "-fobjc-arc", "-O2", "-Wall"])
        .args(["-dynamiclib", "-framework", "Foundation", "mac/nowplaying.m", "-o"])
        .arg(&library)
        .status()
        .expect("clang is needed; install Xcode or its command line tools");
    assert!(built.success(), "the music helper did not compile");
    println!("cargo:rustc-env=EDGEMON_MEDIA_LIB={}", library.display());
}
