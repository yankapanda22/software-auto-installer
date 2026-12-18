fn main() {
    // EXE luôn chạy với quyền Administrator (cài phần mềm, driver, Defender…).
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("tauri-build thất bại");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=scripts");
    println!("cargo:rerun-if-changed=../ui");
}
