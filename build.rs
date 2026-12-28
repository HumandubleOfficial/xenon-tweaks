fn main() {
    println!("cargo:rerun-if-changed=assets");
    winresource::WindowsResource::new()
        .set_icon("assets/icon.ico")
        .set("ProductName", "Xenon Tweaks")
        .set("FileDescription", "Xenon Tweaks")
        .set_manifest_file("assets/app.manifest")
        .compile()
        .expect("embedding the icon and manifest failed");
}
