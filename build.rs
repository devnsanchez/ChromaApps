use base64::prelude::{BASE64_STANDARD, Engine as _};
use sha2::{Digest, Sha256};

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
    // The test template is also rendered directly by Node. The shipped document
    // must allow only its own scripts, including on Windows CRLF checkouts.
    let mut policy = String::from("script-src");
    let scripts = html.split("<script>").skip(1);
    assert_eq!(scripts.clone().count(), 6, "Scripts Chroma inattendus");
    for block in scripts {
        let (script, _) = block.split_once("</script>").expect("Script non fermé");
        let normalized = script.replace("\r\n", "\n").replace('\r', "\n");
        let hash = BASE64_STANDARD.encode(Sha256::digest(normalized));
        policy.push_str(&format!(" 'sha256-{hash}'"));
    }
    let marker = "script-src 'unsafe-inline'";
    assert_eq!(
        html.matches(marker).count(),
        1,
        "Politique de scripts absente"
    );
    let html = html.replacen(marker, &policy, 1);
    std::fs::write(out_dir.join("index.html"), html).expect("Intégration de l’interface");
}

fn embed_package(dest: std::path::PathBuf, variable: &str, service: &str) {
    println!("cargo:rerun-if-env-changed={variable}");
    let bytes = match std::env::var_os(variable) {
        Some(path) => {
            let path = std::path::PathBuf::from(path);
            assert!(path.is_absolute(), "Modèle MSI local attendu");
            println!("cargo:rerun-if-changed={}", path.display());
            let bytes = std::fs::read(path).expect("Lecture du modèle MSI");
            let text = String::from_utf8_lossy(&bytes).replace('\0', "");
            assert!(
                bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
                    && text.contains(service)
                    && text.contains("S-1-0-0")
                    && !text.contains("S-1-5-21-"),
                "Seul le modèle MSI neutre est autorisé"
            );
            bytes
        }
        // A plain Cargo build stays usable without WiX or an installer.
        None => Vec::new(),
    };
    std::fs::write(dest, bytes).expect("Intégration du modèle MSI");
}

fn main() {
    let out_dir = std::path::PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    embed_ui(&out_dir);
    embed_package(
        out_dir.join("aura.msi"),
        "CHROMA_AURA_TEMPLATE",
        "RustCoreChromaAura",
    );
    embed_package(
        out_dir.join("sensors.msi"),
        "CHROMA_SENSORS_TEMPLATE",
        "RustCoreChromaSensors",
    );
    println!("cargo:rerun-if-changed=assets/Chroma.ico");
    // Explorer and Task Manager read each executable's own version resource.
    for (binary, description) in [
        ("RustCoreChroma", "RustCore Chroma"),
        ("chroma-cli", "RustCore Chroma · Ligne de commande"),
        ("ChromaAura", "RustCore Chroma · Éclairage ASUS"),
        ("ChromaSensors", "RustCore Chroma · Sondes"),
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
