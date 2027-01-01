use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::io::{BufRead, Read};
const ACTIONS: &[&str] = &[
    "status",
    "inventory",
    "devices.list",
    "sensors",
    "profiles.list",
    "settings.get",
    "rgb.check",
    "rgb.probe",
    "kraken.probe",
    "rgb.plan",
    "rgb.apply",
    "rgb.test",
    "razer.check",
    "display.read",
    "display.set",
    "front.read",
    "front.set",
    "front.menu",
    "cooling.catalog",
    "cooling.check",
    "cooling.diagnose",
    "cooling.kraken_apply",
    "cooling.kraken_full",
    "cooling.preview",
    "cooling.simulate",
    "cooling.validate",
    "cooling.preset",
    "cooling.kraken_plan",
];
fn dispatch(action: &str, mut req: Value) -> Result<Value> {
    if action == "list" {
        return Ok(json!({"app":"chroma","actions":ACTIONS}));
    }
    if !req.is_object() || !ACTIONS.contains(&action) {
        bail!("Action ou objet JSON incorrect. Utilise chroma-cli list.")
    }
    req["action"] = json!(action);
    if action == "rgb.apply" && req["boardGen1"] == true {
        req["boardProfileEpoch"] = json!(chroma::lighting::board_profile_epoch());
    }
    if action == "cooling.diagnose" {
        return chroma::cooling::diagnose(&req);
    }
    chroma::dispatch(&chroma::root()?, &req, false)
}
fn mcp(req: &Value) -> Result<Value> {
    match req["method"].as_str().unwrap_or("") {
        "initialize" => Ok(
            json!({"protocolVersion":req["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),"capabilities":{"tools":{}},"serverInfo":{"name":"chroma","version":env!("CARGO_PKG_VERSION")}}),
        ),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({"tools":ACTIONS.iter().map(|action|json!({
            "name":format!("chroma_{}",action.replace('.',"_")),
            "description":format!("RustCore Chroma • {action}. Voir docs/cli.md pour les arguments. Les écritures physiques exigent confirm=true."),
            "inputSchema":{"type":"object","additionalProperties":true},
            "annotations":{"readOnlyHint":!matches!(*action,"rgb.probe"|"kraken.probe"|"rgb.apply"|"rgb.test"|"display.set"|"front.set"|"front.menu"|"cooling.diagnose"|"cooling.kraken_apply"|"cooling.kraken_full")}
        })).collect::<Vec<_>>()})),
        "tools/call" => {
            let p = &req["params"];
            let action = ACTIONS
                .iter()
                .find(|action| p["name"] == format!("chroma_{}", action.replace('.', "_")))
                .context("Outil inconnu")?;
            let args = if p["arguments"].is_null() {
                json!({})
            } else {
                p["arguments"].clone()
            };
            Ok(match dispatch(action, args) {
                Ok(data) => {
                    json!({"content":[{"type":"text","text":data.to_string()}],"isError":data["ok"]==false})
                }
                Err(e) => json!({"content":[{"type":"text","text":e.to_string()}],"isError":true}),
            })
        }
        _ => bail!("Méthode inconnue"),
    }
}
fn run() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let a = args.next().unwrap_or_else(|| "list".to_owned());
    if a == "mcp" {
        for line in std::io::stdin().lock().lines() {
            let Ok(req) = serde_json::from_str::<Value>(&line?) else {
                continue;
            };
            if req.get("id").is_none() {
                continue;
            }
            let mut answer = json!({"jsonrpc":"2.0","id":req["id"]});
            match mcp(&req) {
                Ok(v) => answer["result"] = v,
                Err(e) => answer["error"] = json!({"code":-32602,"message":e.to_string()}),
            }
            println!("{answer}");
        }
        return Ok(());
    }
    let mut data = args.next().unwrap_or_else(|| "{}".into());
    if data == "-" {
        data.clear();
        std::io::stdin().take(2_000_000).read_to_string(&mut data)?;
    }
    let v = dispatch(
        &a,
        serde_json::from_str(data.trim_start_matches('\u{feff}'))?,
    )?;
    println!("{}", serde_json::to_string_pretty(&v)?);
    if v["ok"] == false {
        std::process::exit(2)
    }
    Ok(())
}
fn main() {
    if let Some(code) = chroma::cooling::diagnostic_helper() {
        std::process::exit(code);
    }
    if let Err(e) = run() {
        eprintln!("{}", json!({"ok":false,"error":format!("{e:#}")}));
        std::process::exit(1)
    }
}
