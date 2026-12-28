use anyhow::{Result, ensure};
use chroma::aura;
use serde_json::json;
fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    ensure!(
        args.first().is_some_and(|s| s == "--confirm-asus"),
        "Session globale suspendue. Lire docs/materiel-rgb.md."
    );
    let duration = args
        .get(1)
        .map(|s| s.parse::<u64>())
        .transpose()?
        .unwrap_or(15)
        .min(300);
    let status = aura::run(&json!({"action":"aura.start","confirm":true}))?;
    println!("{status}");
    let res = (|| -> Result<()> {
        let response = aura::run(
            &json!({"action":"aura.apply","confirm":true,"colors":{"board":"#A900FF","monitor":"#A900FF"}}),
        )?;
        println!("{response}");
        if response["results"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|r| r["ok"] == true))
        {
            std::thread::sleep(std::time::Duration::from_secs(duration));
        }
        Ok(())
    })();
    let closed = aura::run(&json!({"action":"aura.stop","confirm":true}))?;
    println!("{closed}");
    res
}
