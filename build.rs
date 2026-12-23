fn main() {
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=app.ico");
    winresource::WindowsResource::new()
        .set_manifest_file("app.manifest")
        .set_icon("app.ico")
        .set("FileDescription", "MicaFocus")
        .set("ProductName", "MicaFocus")
        .compile()
        .expect("Windows SDK resource compiler required");
}
