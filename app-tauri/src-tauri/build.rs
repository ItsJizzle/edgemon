fn main() {
    // The Rust wrapper for gtk-layer-shell is built against an older GTK than
    // Tauri's, so link the system library directly (see src/layer.rs).
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-lib=gtk-layer-shell");
    }
    tauri_build::build()
}
