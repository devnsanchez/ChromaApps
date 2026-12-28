//! Strict, one-way translation into previews. No source path, USB serial,
//! program rule or foreign command is propagated into a Chroma profile.
use serde_json::{Value, json};
use std::{
    env,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

fn text(path: &Path) -> Option<String> {
    const LIMIT: u64 = 4 * 1024 * 1024;
    let file = File::open(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut buffer = String::new();
    file.take(LIMIT + 1).read_to_string(&mut buffer).ok()?;
    (buffer.len() <= LIMIT as usize).then_some(buffer)
}

fn load(path: &Path) -> Option<Value> {
    serde_json::from_str(text(path)?.trim_start_matches('\u{feff}')).ok()
}

fn selected(doc: &Value) -> Option<&Value> {
    let id = doc["activeProfileId"].as_str().filter(|s| !s.is_empty())?;
    let mut matching = doc["profiles"].as_array()?.iter().filter(|v| v["id"] == id);
    let active = matching.next()?;
    matching.next().is_none().then_some(active)
}

fn label(v: &Value) -> Option<&str> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
}

fn rgb(v: &Value) -> Option<String> {
    let raw = v.as_str()?;
    let raw = raw.strip_prefix('#').unwrap_or(raw);
    (raw.len() == 6 && raw.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("#{}", raw.to_ascii_uppercase()))
}

fn level(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| (0.0..=1.0).contains(n))
}

fn lighting(p: &Value) -> Option<(Value, &str)> {
    let channels = p["channelSettings"].as_array()?;
    let mut active_id = None;
    let mut preview = json!({"name":label(&p["name"]),"brightness":level(&p["globalBrightness"]),
        "colors":{"logo":null,"ring":null,"all":null},"zones":{}});
    for channel in channels {
        let Some(id) = channel["deviceUniqueId"]
            .as_str()
            .filter(|id| id.starts_with("kraken_x-"))
        else {
            continue;
        };
        let Some(zone @ ("logo" | "ring" | "all")) = channel["channelName"].as_str() else {
            continue;
        };
        if active_id.is_some_and(|prev| prev != id) || !preview["zones"][zone].is_null() {
            return None;
        }
        let mode = &channel["mode"];
        let mode_name = label(&mode["modeName"])?;
        active_id = Some(id);
        let palette = mode["ledRgbs"]
            .as_array()
            .and_then(|a| a.iter().map(rgb).collect::<Option<Vec<_>>>());
        let fixed = if mode_name == "Fixed" && channel["swLightingEnabled"] != true {
            Some(palette.as_ref().filter(|a| a.len() == 1)?[0].as_str())
        } else {
            None
        };
        preview["zones"][zone] =
            json!({"brightness":level(&channel["brightness"]),"mode":mode_name,"palette":palette});
        preview[zone] = json!(fixed);
        preview["colors"][zone] = json!(fixed);
    }
    Some((preview, active_id?))
}

fn thermal(p: &Value, id: &str) -> Option<Value> {
    let mut out = json!({});
    for channel in p["channelSettings"].as_array()? {
        let Some(zone @ ("fan" | "pump")) = channel["channelName"].as_str() else {
            continue;
        };
        if channel["deviceIdentifier"]["uniqueId"] != id {
            continue;
        }
        if !out[zone].is_null() {
            return None;
        }
        let mode = &channel["mode"];
        let preset = label(&mode["type"])?;
        let source = label(&mode["temperatureOption"])?;
        let count = mode["customThresholds"].as_array().map(Vec::len);
        // Never translate an undocumented CAM curve to a safe actuator command.
        out[zone] = json!({"mode":preset,"source":source,
            "stored_fixed":mode["fixedFanPercentage"].as_u64().filter(|n|*n<=100),
            "threshold_count":count,"curve":null,"verified":false});
    }
    (!out["fan"].is_null() || !out["pump"].is_null()).then_some(out)
}

fn summarize(lighting_doc: &Value, cooling_doc: &Value, master_doc: &Value) -> Value {
    let light = selected(lighting_doc);
    let cool = selected(cooling_doc);
    let master = selected(master_doc);
    let linked = matches!((master,light,cool),(Some(m),Some(l),Some(c))
        if m["lightingProfileId"]==l["id"] && m["coolingProfileId"]==c["id"]);
    let available = light.and_then(lighting);
    let profiles: Vec<_> = lighting_doc["profiles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(lighting)
        .map(|(preview, _)| preview)
        .collect();
    let mut warnings = vec![];
    let (mut preview, id) = available.unwrap_or_else(|| {
        warnings.push("Aucun profil Kraken X2 actif et non ambigu dans le fichier d’éclairage.");
        (
            json!({"name":null,"colors":{},"logo":null,"ring":null,"all":null,"zones":{}}),
            "",
        )
    });
    if !linked {
        warnings.push("Les profils actifs ne correspondent pas tous au profil maître CAM.")
    }
    if let Some(global) = preview["all"].as_str()
        && ["ring", "logo"]
            .iter()
            .any(|z| preview[*z].as_str().is_some_and(|v| v != global))
    {
        warnings.push("Couleur globale différente des zones. Priorité effective à vérifier.");
    }
    let cooling = cool.filter(|_| !id.is_empty()).and_then(|p| thermal(p, id));
    if cooling.is_some() {
        warnings.push(
            "Courbes exactes à vérifier. Les valeurs du mode fixe ne mesurent pas la vitesse.",
        );
    } else {
        warnings.push("Aucune correspondance de refroidissement confirmée pour ce Kraken.");
    }
    preview["available"] = json!(!id.is_empty());
    preview["master"] = json!(master.and_then(|m| label(&m["name"])));
    preview["linked"] = json!(linked);
    preview["profiles"] = json!(profiles);
    preview["cooling"] = cooling.unwrap_or_else(|| json!({}));
    preview["warnings"] = json!(warnings);
    preview
}

// A CAM log records the requested curve, never proof that it was written.
// The channel numbers here are the Kraken X immediate duty cycle identifiers.
fn logged_curve(line: &str) -> Option<(&'static str, Value)> {
    const MARKER: &str = r#"Received new cooling configuration config=CoolingConfig { temp_source: TemperatureSource { device_id: Fwk1("0#KrakenX"), channel_id: 0 }, rpm_target: RpmControlTarget { device_id: Fwk1("0#KrakenX"), channel_id: "#;
    let (_, config) = line.split_once(MARKER)?;
    let timestamp = line.split_ascii_whitespace().next()?;
    if !(19..=40).contains(&timestamp.len())
        || timestamp.as_bytes()[10] != b'T'
        || !timestamp
            .bytes()
            .all(|b| b.is_ascii_digit() || b"-+:TZ.".contains(&b))
    {
        return None;
    }
    let (id, rest) = config.split_once(" }, curve: [")?;
    let channel = match id {
        "0" => "fan",
        "64" => "pump",
        _ => return None,
    };
    let (points, rest) = rest.split_once("], hysteresis_time_seconds: ")?;
    let hysteresis = rest
        .split_once(',')?
        .0
        .parse::<f64>()
        .ok()
        .filter(|t| (0.0..=600.0).contains(t))?;
    let mut curve = Vec::<[u8; 2]>::new();
    for pair in points.split(", ") {
        let (temp, duty) = pair
            .strip_prefix("CurvePoint(")?
            .strip_suffix("%)")?
            .split_once("°C => ")?;
        let temp = temp.parse::<u8>().ok()?;
        let duty = duty.parse::<f64>().ok()?;
        if !(0.0..=100.0).contains(&duty)
            || duty.fract() != 0.0
            || temp > 100
            || curve.last().is_some_and(|p| p[0] >= temp)
        {
            return None;
        }
        curve.push([temp, duty as u8]);
    }
    if curve.len() < 2 {
        return None;
    }
    Some((
        channel,
        json!({"timestamp":timestamp,"points":curve,"hysteresis_s":hysteresis,
        "source":"Liquid","verified":false}),
    ))
}

fn history(log: &str) -> Value {
    let mut out = json!({});
    for line in log.lines().rev() {
        if let Some((channel, data)) = logged_curve(line)
            && out[channel].is_null()
        {
            out[channel] = data;
        }
        if !out["fan"].is_null() && !out["pump"].is_null() {
            break;
        }
    }
    out
}

pub(super) fn cam() -> Value {
    let root = env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|p| p.join(r"NZXT CAM\DataStorage\latest"));
    let read = |name: &str| {
        root.as_ref()
            .and_then(|p| {
                let user = p.join("user").join(name);
                if user.exists() {
                    load(&user)
                } else {
                    load(&p.join(name))
                }
            })
            .unwrap_or_default()
    };
    let mut preview = summarize(
        &read("lightingController.json"),
        &read("coolingController.json"),
        &read("masterProfileController.json"),
    );
    preview["history"] = env::var_os("APPDATA")
        .and_then(|p| text(&PathBuf::from(p).join(r"NZXT CAM\logs\cam.log")))
        .map(|log| history(&log))
        .unwrap_or_else(|| json!({}));
    preview
}

fn aura(xml: &str) -> Option<Value> {
    let opt = roxmltree::ParsingOptions {
        nodes_limit: 50_000,
        allow_dtd: false,
        ..Default::default()
    };
    let document = roxmltree::Document::parse_with_options(xml, opt).ok()?;
    let root = document.root_element();
    let get = |tag: &str| root.children().find(|n| n.has_tag_name(tag))?.text();
    if !root.has_tag_name("root") || get("header")? != "ASUS_AURA" || get("version")? != "1.2" {
        return None;
    }
    let mut scenes = vec![];
    for dev in root.children().filter(|n| n.has_tag_name("device")) {
        let Some(device @ ("Group" | "Mainboard" | "AddressableStrip")) = dev.attribute("key")
        else {
            continue;
        };
        let enabled = dev
            .children()
            .find(|n| n.has_tag_name("isenabled"))
            .and_then(|n| n.text())
            .and_then(|s| match s {
                "0" => Some(false),
                "1" => Some(true),
                _ => None,
            });
        for scene in dev.children().filter(|n| n.has_tag_name("scene")) {
            let Some(state @ ("S0" | "Non-S0")) = scene.attribute("key") else {
                continue;
            };
            for mode in scene.children().filter(|n| n.has_tag_name("mode")) {
                let mut leds = vec![];
                for led in mode.children().filter(|n| n.has_tag_name("led")) {
                    let value = |tag: &str| led.children().find(|n| n.has_tag_name(tag))?.text();
                    let Some(zone @ ("Mainboard_Master" | "AddressableStrip")) =
                        value("DeviceName")
                    else {
                        continue;
                    };
                    let scalar =
                        |tag: &str| value(tag)?.parse::<f64>().ok().filter(|v| v.is_finite());
                    leds.push(json!({"zone":zone,"key":led.attribute("key").and_then(|s|s.parse::<u32>().ok()),
                        "raw":value("color").and_then(|s|s.parse::<u32>().ok()),
                        "hue":scalar("hue"),"saturation":scalar("saturation"),"lightness":scalar("lightness")}));
                }
                if !leds.is_empty() {
                    scenes.push(json!({"device":device,"state":state,"enabled":enabled,
                    "mode":mode.attribute("key").and_then(|s|s.parse::<u32>().ok()),"leds":leds}));
                }
            }
        }
    }
    (!scenes.is_empty()).then(|| json!({"version":"1.2","scenes":scenes}))
}

pub(super) fn asus() -> Value {
    let profile = ["ProgramFiles(x86)", "ProgramFiles"]
        .into_iter()
        .filter_map(env::var_os)
        .find_map(|p| {
            text(&PathBuf::from(p).join(r"LightingService\LastProfile.xml")).and_then(|x| aura(&x))
        });
    let mut scenarios = vec![];
    if let Some(files)=env::var_os("LOCALAPPDATA").map(PathBuf::from)
        .and_then(|p|p.join(r"Packages\B9ECED6F.ArmouryCrate_qmba6cd70vzyy\LocalState\ScenarioProfile\UserProfile").read_dir().ok()){
        for file in files.flatten().take(100) {
            if !file.file_type().is_ok_and(|t|t.is_file())||file.path().extension().is_none_or(|e|e!="json"){continue}
            let Some(v)=load(&file.path())else{continue};
            let Some(name)=label(&v["ProfileName"])else{continue};
            let Some(items)=v["ControlItemList"].as_array() else {continue};
            let mut profile=json!({"name":name});
            for field in items.iter().filter(|f|f["IsControlItemEnable"]==true){
                match field["AppTag"].as_str(){
                    Some("AURA_Sync") => profile["mode"]=json!(label(&field["Mode"])),
                    Some("AURA_Brightness") => profile["raw_brightness"]=json!(field["Mode"].as_str().and_then(|s|s.parse::<u32>().ok())),
                    _=>{}
                }
            }
            if !profile["mode"].is_null()||!profile["raw_brightness"].is_null(){scenarios.push(profile);}
        }
    }
    json!({"available":profile.is_some()||!scenarios.is_empty(),"aura":profile,"scenarios":scenarios,
        "detail":"Réglages enregistrés. La correspondance des indices Aura avec les LED physiques reste à vérifier."})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_preserves_separate_channels_and_hides_serials() {
        let channels:Vec<_>=[("logo","A900FF"),("ring","a900ff"),("all","FFFFFF")].into_iter()
            .map(|(z,c)|json!({"deviceUniqueId":"kraken_x-secret","channelName":z,"mode":{"modeName":"Fixed","ledRgbs":[c]}})).collect();
        let l = json!({"activeProfileId":"l","profiles":[{"id":"l","name":"razer","channelSettings":channels}]});
        let c = json!({"activeProfileId":"c","profiles":[{"id":"c","channelSettings":[{"deviceIdentifier":{"uniqueId":"kraken_x-secret"},"channelName":"fan",
            "mode":{"type":"Performance","temperatureOption":"Liquid","fixedFanPercentage":40,"customThresholds":[]}}]}]});
        let m = json!({"activeProfileId":"m","profiles":[{"id":"m","lightingProfileId":"l","coolingProfileId":"c"}]});
        let preview = summarize(&l, &c, &m);
        assert_eq!(
            preview["colors"],
            json!({"all":"#FFFFFF","ring":"#A900FF","logo":"#A900FF"})
        );
        assert_eq!(preview["linked"], true);
        assert_eq!(preview["cooling"]["fan"]["stored_fixed"], 40);
        assert!(preview["cooling"]["fan"]["curve"].is_null());
        assert!(!preview.to_string().contains("secret"));
        assert_eq!(preview, summarize(&l, &c, &m));
    }
    #[test]
    fn reject_invalid_or_ambiguous_documents() {
        assert_eq!(
            summarize(&Value::Null, &Value::Null, &Value::Null)["available"],
            false
        );
        assert!(
            selected(&json!({"activeProfileId":"a","profiles":[{"id":"a"},{"id":"a"}]})).is_none()
        );
        assert!(rgb(&json!("FF#0000")).is_none());
        assert!(aura("<root><header>ASUS_AURA</header><version>2.0</version></root>").is_none());
        assert!(aura("<!DOCTYPE foo><root/>").is_none());
    }
    #[test]
    fn historical_requests_are_distinct_from_measurements() {
        let log = r#"2026-01-05T13:02:09+01:00 INFO private Received new cooling configuration config=CoolingConfig { temp_source: TemperatureSource { device_id: Fwk1("0#KrakenX"), channel_id: 0 }, rpm_target: RpmControlTarget { device_id: Fwk1("0#KrakenX"), channel_id: 64 }, curve: [CurvePoint(20°C => 70.00%), CurvePoint(40°C => 80.00%)], hysteresis_time_seconds: 5.0, recency_bias: 0.0 }"#;
        let h = history(log);
        assert_eq!(h["pump"]["verified"], false);
        assert_eq!(h["pump"]["points"], json!([[20, 70], [40, 80]]));
        assert!(!h.to_string().contains("private"));
        assert_eq!(history(&log.replace("80.00%", "180%")), json!({}));
        assert_eq!(history(&log.replace("40°C", "10°C")), json!({}));
        assert_eq!(history(&log.replace("0#KrakenX", "1#KrakenX")), json!({}));
    }
}
