//! Passive discovery only. Neither a running process nor an installed suite
//! grants access to a device. Each hardware transport performs its own checks.
use super::{BTreeMap, BTreeSet, CAM_EXES, SERVICE_RUNNING, Value, json};

const RGB: &[&str] = &["lighting"];
const FANS: &[&str] = &["cooling"];
const BOTH: &[&str] = &["lighting", "cooling"];
const PC: &[&str] = &["board", "kraken"];
const DESK: &[&str] = &["keyboard", "mouse", "dock"];
const ALL: &[&str] = &["board", "kraken", "monitor", "keyboard", "mouse", "dock"];

struct Manager {
    id: &'static str,
    names: &'static [&'static str],
    service: &'static str,
    programs: &'static [&'static str],
    capabilities: &'static [&'static str],
    targets: &'static [&'static str],
}

macro_rules! manager {
    ($id:literal, $names:expr, $service:literal, $programs:expr, $capabilities:expr, $targets:expr) => {
        Manager {
            id: $id,
            names: $names,
            service: $service,
            programs: $programs,
            capabilities: $capabilities,
            targets: $targets,
        }
    };
}

// Keep the first name canonical across language, architecture and version suffixes.
#[rustfmt::skip]
const MANAGERS: &[Manager] = &[
    manager!("cam", &["NZXT CAM"], "CAMService", &CAM_EXES, BOTH, &["kraken"]),
    manager!("armoury", &["Armoury Crate", "ASUS Armoury Crate"], "ArmouryCrateService", &["armourycrate.exe","armourycrate.service.exe"], BOTH, &["monitor","board"]),
    manager!("lighting", &["AURA Service", "ASUS AURA Service"], "LightingService", &["lightingservice.exe"], RGB, &["monitor","board"]),
    manager!("asusfan", &["AsusFanControlService","ASUS Fan Xpert","Fan Xpert"], "AsusFanControlService", &["asusfancontrolservice.exe"], FANS, &["board"]),
    manager!("creator", &["Aura Creator"], "", &["auracreator.exe"], RGB, &["monitor","board"]),
    manager!("openrgb", &["OpenRGB"], "", &["openrgb.exe"], RGB, ALL),
    manager!("signalrgb", &["SignalRGB", "Signal RGB"], "", &["signalrgb.exe","signalrgbcore.exe","whirlwindfx.exe"], BOTH, ALL),
    manager!("fancontrol", &["FanControl", "Fan Control"], "", &["fancontrol.exe"], FANS, PC),
    manager!("liquidctl", &["liquidctl"], "", &["liquidctl.exe"], BOTH, PC),
    manager!("icue", &["CORSAIR iCUE", "iCUE"], "CorsairService", &["icue.exe","corsair.service.exe"], BOTH, ALL),
    manager!("synapse", &["Razer Synapse"], "", &["razer synapse.exe", "razer synapse 3.exe","razerappengine.exe"], RGB, DESK),
    manager!("rustsynapse", &["RustSynapse"], "", &["rustsynapse.exe"], RGB, DESK),
    manager!("lconnect", &["L-Connect 3", "LIAN LI L-Connect 3"], "", &["l-connect 3.exe","l-connect-service.exe"], BOTH, PC),
    manager!("argus", &["Argus Monitor"], "", &["argusmonitor.exe"], FANS, PC),
    manager!("speedfan", &["SpeedFan"], "", &["speedfan.exe"], FANS, &["board"]),
    manager!("msi", &["MSI Center", "MSI Dragon Center"], "", &["msi center.exe","dragon center.exe"], BOTH, &["board","gpu"]),
    manager!("mystic", &["MSI Mystic Light", "Mystic Light"], "", &["mysticlight.exe","ledkeeper2.exe"], RGB, &["board","gpu"]),
    manager!("afterburner", &["MSI Afterburner"], "", &["msiafterburner.exe"], FANS, &["gpu"]),
    manager!("gcc", &["GIGABYTE Control Center"], "", &[], BOTH, &["board","gpu"]),
    manager!("fusion", &["RGB Fusion", "GIGABYTE RGB Fusion"], "", &["rgbfusion.exe"], RGB, &["board","gpu"]),
    manager!("polychrome", &["ASRock Polychrome RGB", "ASRock Polychrome SYNC"], "", &["asrpolychromergb.exe"], RGB, &["board"]),
    manager!("ghub", &["Logitech G HUB"], "", &["lghub.exe","lghub_agent.exe"], RGB, DESK),
    manager!("steelseries", &["SteelSeries GG", "SteelSeries Engine"], "", &["steelseriesgg.exe","steelseriesengine.exe"], RGB, DESK),
    manager!("ghelper", &["G-Helper"], "", &["ghelper.exe"], BOTH, &["keyboard","board"]),
];

impl Manager {
    fn matches(&self, name: &str) -> bool {
        let name = name.trim();
        self.names.iter().any(|alias| {
            name.get(..alias.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(alias))
                && name[alias.len()..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric())
        })
    }

    fn detail(&self) -> &'static str {
        match self.id {
            "cam" => {
                "Si le Kraken est occupé, vérifie NZXT CAM. Son service seul peut rester actif."
            }
            "armoury" => "Vérifie Aura Sync et Fan Xpert avant de changer de gestionnaire.",
            "lighting" => "Vérifie les cibles synchronisées dans Aura.",
            "asusfan" => "Préserve la régulation actuelle et Q-Fan.",
            "rustsynapse" => {
                "Les opérations USB de RustSynapse ont priorité sur les effets de Chroma."
            }
            _ if self.capabilities.contains(&"cooling") => {
                "Vérifie les courbes et les canaux actifs avant toute modification."
            }
            _ => "Vérifie les appareils sélectionnés dans ce logiciel.",
        }
    }
}

pub(super) fn recognized(name: &str) -> bool {
    MANAGERS.iter().any(|m| m.matches(name))
        || ["ASUS ", "AURA ", "CPUID HWMonitor"]
            .iter()
            .any(|s| name.starts_with(s))
}

pub(super) fn detect(
    versions: &BTreeMap<String, String>,
    processes: Option<&BTreeSet<String>>,
    service: impl Fn(&str) -> Option<u32>,
) -> Vec<Value> {
    let mut rows = vec![];
    for m in MANAGERS {
        let state = if m.service.is_empty() {
            Some(0)
        } else {
            service(m.service)
        };
        let matched = versions.iter().find(|(name, _)| m.matches(name));
        let version = matched.map(|(_, v)| v).filter(|v| !v.is_empty());
        let program =
            processes.is_some_and(|names| m.programs.iter().any(|exe| names.contains(*exe)));
        let service_found = state.is_some_and(|s| s != 0);
        let installed = matched.is_some() || program || service_found;
        if !installed && state.is_some() {
            continue;
        }
        let running = program || state == Some(SERVICE_RUNNING);
        rows.push(json!({
            "id":m.id, "name":m.names[0], "version":version, "installed":installed,
            "running":running, "known":running || (state.is_some() && processes.is_some()),
            "confirmed":false, "targets":m.targets, "detail":m.detail(),
            "capabilities":m.capabilities, "service":(!m.service.is_empty()).then_some(m.service),
            "evidence":{"registered":matched.is_some(),"process":program,"service":service_found}
        }));
    }
    rows
}

pub(super) fn vendor(code: &str) -> Option<&'static str> {
    match code.split_once(':')?.0 {
        "1532" => Some("Razer"),
        "1E71" => Some("NZXT"),
        "0B05" => Some("ASUS"),
        "1B1C" => Some("Corsair"),
        "046D" => Some("Logitech"),
        "1038" => Some("SteelSeries"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendors_never_assign_a_protocol() {
        assert_eq!(vendor("1532:BEEF"), Some("Razer"));
        assert_eq!(vendor("1E71:0000"), Some("NZXT"));
        assert_eq!(vendor("0066:1532"), None);
        assert_eq!(vendor("0B05"), None);
    }

    #[test]
    fn installed_apps_without_versions_and_portable_controllers_are_detected_once() {
        let versions = BTreeMap::from([
            ("Corsair iCUE 5 Software".into(), "5.1".into()),
            ("iCUE".into(), "5.1".into()),
            ("Fan Control".into(), String::new()),
            ("OpenRGBextra".into(), "1".into()),
        ]);
        let processes = BTreeSet::from(["signalrgb.exe".into(), "msiafterburner.exe".into()]);
        let rows = detect(&versions, Some(&processes), |s| {
            Some(if s == "CAMService" {
                SERVICE_RUNNING
            } else {
                0
            })
        });
        assert_eq!(rows.len(), 5);
        let get = |id| rows.iter().find(|r| r["id"] == id).unwrap();
        assert_eq!(get("icue")["version"], "5.1");
        assert!(get("fancontrol")["version"].is_null());
        assert_eq!(get("fancontrol")["capabilities"], json!(["cooling"]));
        assert_eq!(get("fancontrol")["running"], false);
        assert_eq!(get("afterburner")["targets"], json!(["gpu"]));
        assert_eq!(get("signalrgb")["running"], true);
        assert_eq!(get("cam")["evidence"]["service"], true);
        assert!(rows.iter().all(|row| row["confirmed"] == false));
    }

    #[test]
    fn missing_permissions_do_not_establish_installation_or_control() {
        let rows = detect(&BTreeMap::new(), None, |_| None);
        assert!(!rows.is_empty());
        assert!(
            rows.iter()
                .all(|r| r["known"] == false && r["installed"] == false && r["running"] == false)
        );
        assert!(detect(&BTreeMap::new(), Some(&BTreeSet::new()), |_| Some(0)).is_empty());
        assert!(!recognized("FanController"));
        assert!(recognized("razer SYNAPSE 4"));
    }
}
