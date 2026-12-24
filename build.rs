fn main() {
    println!("cargo:rerun-if-changed=assets/icone.ico");
    println!("cargo:rerun-if-changed=assets/app.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut r = winresource::WindowsResource::new();
        r.set_icon("assets/icone.ico")
            .set_manifest_file("assets/app.manifest")
            .set("ProductName", "Plein Régime")
            .set("FileDescription", "Plein Régime")
            .set_language(0x040c);
        // Seul le programme principal embarque l'icône et la demande d'administrateur.
        r.set_output_directory(&std::env::var("OUT_DIR").unwrap());
        r.compile().expect("ressources Windows");
    }
}
