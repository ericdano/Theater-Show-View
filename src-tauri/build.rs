fn main() {
    // iOS talk calls Swift functions in the app (TalkBridge.swift). The
    // static library the app links finds them there; the dynamic library
    // Cargo builds alongside it (unused on iOS) leaves them to load time.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        println!("cargo:rustc-cdylib-link-arg=-Wl,-undefined,dynamic_lookup");
    }
    tauri_build::build()
}
