fn main() {
    slint_build::compile("ui/app.slint").expect("failed to compile Slint UI");

    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default() == "windows" {
        println!("cargo:rerun-if-changed=windows/icon.ico");
        println!("cargo:rerun-if-changed=windows/vykar-gui.manifest");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("windows/icon.ico");
        res.set_manifest_file("windows/vykar-gui.manifest");
        res.compile().expect("failed to compile Windows resources");
    }
}
