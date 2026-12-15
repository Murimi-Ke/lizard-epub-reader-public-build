fn main() {
    // tauri-build embeds the window icon at compile time but doesn't watch the
    // icon files, so regenerated icons were silently ignored until a clean build.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
