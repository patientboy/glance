fn main() {
    // The window/taskbar icon is embedded at compile time; rebuild when it changes.
    println!("cargo:rerun-if-changed=icons");
    tauri_build::build()
}
