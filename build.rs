fn main() {
    println!("cargo:rerun-if-changed=snaptool.ico");
    println!("cargo:rerun-if-changed=app.manifest");
    winresource::WindowsResource::new()
        .set_icon("snaptool.ico")
        .set_manifest_file("app.manifest")
        .compile()
        .unwrap();
}
