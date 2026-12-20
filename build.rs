fn main() {
    println!("cargo:rerun-if-changed=assets/logo/icon.ico");

    #[cfg(target_os = "windows")]
    {
        let mut res = tauri_winres::WindowsResource::new();
        res.set_icon("assets/logo/icon.ico");
        res.compile().expect("failed to embed assets/logo/icon.ico");
    }
}
