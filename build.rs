fn embed_ui(out_dir: &std::path::Path) {
    let read = |file: &str| {
        println!("cargo:rerun-if-changed={file}");
        std::fs::read_to_string(file).unwrap_or_else(|e| panic!("Lecture de {file} : {e}"))
    };
    let mut html = read("ui/index.html");
    for (marker, file) in [
        ("/*STYLE*/", "ui/style.css"),
        ("/*COOLSTYLE*/", "ui/cooling.css"),
        ("<!--LOGO-->", "assets/brand.svg"),
        ("/*ICONS*/", "ui/icons.js"),
        ("/*RIG*/", "ui/rig.js"),
        ("/*COOL*/", "ui/cooling.js"),
        ("/*MONITOR*/", "ui/monitor.js"),
        ("/*APP*/", "ui/app.js"),
    ] {
        assert!(html.contains(marker), "Repère HTML absent : {marker}");
        html = html.replace(marker, &read(file));
    }
    std::fs::write(out_dir.join("index.html"), html).expect("Intégration de l’interface");
}

fn main() {
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    embed_ui(&out_dir);
    println!("cargo:rerun-if-env-changed=CHROMA_AURA_TEMPLATE");
    let dest = out_dir.join("aura.msi");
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
