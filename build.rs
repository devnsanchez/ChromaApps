fn main() {
    println!("cargo:rerun-if-env-changed=CHROMA_AURA_TEMPLATE");
    let dest = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("aura.msi");
    let bytes = match std::env::var_os("CHROMA_AURA_TEMPLATE") {
        Some(path) => {
            let path = std::path::PathBuf::from(path);
            assert!(path.is_absolute(), "Modèle ASUS local attendu");
            println!("cargo:rerun-if-changed={}", path.display());
            let bytes = std::fs::read(path).expect("Lecture du modèle ASUS");
            let text = String::from_utf8_lossy(&bytes).replace('\0', "");
            assert!(
                bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
                    && text.contains("RustCoreChromaAura")
                    && text.contains("S-1-0-0")
                    && !text.contains("S-1-5-21-"),
                "Seul le modèle MSI neutre est autorisé"
            );
            bytes
        }
        // A plain Cargo build stays usable without WiX or an installer.
        None => Vec::new(),
    };
    std::fs::write(dest, bytes).expect("Intégration du modèle ASUS");
    println!("cargo:rerun-if-changed=assets/Chroma.ico");
    // Explorer and Task Manager read each executable's own version resource.
    for (binary, description) in [
        ("RustCoreChroma", "RustCore Chroma"),
        ("chroma-cli", "RustCore Chroma · Ligne de commande"),
        ("ChromaAura", "RustCore Chroma · Éclairage ASUS"),
    ] {
        winresource::WindowsResource::new()
            .set_icon("assets/Chroma.ico")
            .set("ProductName", "RustCore Chroma")
            .set("FileDescription", description)
            .set("InternalName", binary)
            .set("OriginalFilename", &format!("{binary}.exe"))
            .compile_for(binary)
            .expect("Ressources Windows de RustCore Chroma");
    }
}
