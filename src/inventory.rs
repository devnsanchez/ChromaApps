//! Inventaire passif. Ce module n'ouvre aucun handle vers un périphérique.
mod managers;
mod profiles;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    ptr::null,
};
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::*,
    Foundation::{ERROR_SERVICE_DOES_NOT_EXIST, GetLastError},
    System::{Services::*, SystemInformation::*},
};
use winreg::{RegKey, enums::*};

fn reg_text(key: &RegKey, name: &str) -> Option<String> {
    let value = key.get_value::<String, _>(name).ok()?;
    let value = value.trim().trim_end_matches('\0').trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn pnp() -> Option<Vec<String>> {
    // The device list may grow between the two API calls on hotplug.
    for _ in 0..3 {
        let flags = CM_GETIDLIST_FILTER_PRESENT;
        let mut size = 0;
        if unsafe { CM_Get_Device_ID_List_SizeW(&mut size, null(), flags) } != CR_SUCCESS
            || !(1..=4_194_304).contains(&size)
        {
            return None;
        }
        let mut buf = vec![0u16; size as usize];
        match unsafe { CM_Get_Device_ID_ListW(null(), buf.as_mut_ptr(), size, flags) } {
            CR_BUFFER_SMALL => continue,
            CR_SUCCESS => {
                return Some(
                    buf.split(|c| *c == 0)
                        .take_while(|id| !id.is_empty())
                        .map(|s| String::from_utf16_lossy(s).to_ascii_uppercase())
                        .collect(),
                );
            }
            _ => break,
        }
    }
    None
}

fn monitor_name(edid: &[u8]) -> Option<String> {
    let base = edid.get(..128)?;
    if base[..8] != [0, 255, 255, 255, 255, 255, 255, 0]
        || base.iter().copied().fold(0u8, u8::wrapping_add) != 0
    {
        return None;
    }
    // Descriptor FC only. In particular never return the serial descriptor FF.
    let descriptor = base[54..126]
        .as_chunks::<18>()
        .0
        .iter()
        .find(|d| d[..5] == [0, 0, 0, 0xfc, 0])?;
    let name = std::str::from_utf8(&descriptor[5..])
        .ok()?
        .trim_matches([' ', '\n', '\r', '\0']);
    (!name.is_empty() && name.bytes().all(|c| c.is_ascii_graphic() || c == b' '))
        .then(|| name.into())
}

fn dimms() -> Vec<Value> {
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, std::ptr::null_mut(), 0) };
    if !(8..=4_194_304).contains(&size) {
        return vec![];
    }
    let mut data = vec![0u8; size as usize];
    if unsafe { GetSystemFirmwareTable(RSMB, 0, data.as_mut_ptr(), size) } != size {
        return vec![];
    }
    let mut table = &data[8..];
    let mut modules = vec![];
    while table.len() >= 4 && table[0] != 127 {
        let n = table[1] as usize;
        if n < 4 || n > table.len() {
            break;
        }
        let Some(end) = table[n..].windows(2).position(|v| v == [0, 0]) else {
            break;
        };
        let field = |idx: usize| -> Option<String> {
            let i = table[idx].checked_sub(1)? as usize;
            let val = table[n..n + end].split(|c| *c == 0).nth(i)?;
            let s = std::str::from_utf8(val).ok()?.trim();
            (!s.is_empty()).then(|| s.to_string())
        };
        // SMBIOS type 17, occupied memory devices only. Skip asset tags and serials.
        if table[0] == 17 && n >= 27 && table[12..14] != [0, 0] {
            modules.push(json!({"maker":field(23),"part":field(26),
                "configured_mt_s":(n>=34).then(||u16::from_le_bytes([table[32],table[33]])).filter(|s| *s>0 && *s!=65535)}));
        }
        table = &table[n + end + 2..];
    }
    modules
}

fn product(id: &str) -> Option<String> {
    let mut parts = id.split('\\').nth(1)?.split('&');
    let vendor = parts.next()?.strip_prefix("VID_")?;
    let product = parts.next()?.strip_prefix("PID_")?;
    (vendor.len() == 4
        && product.len() == 4
        && vendor
            .bytes()
            .chain(product.bytes())
            .all(|b| b.is_ascii_hexdigit()))
    .then(|| format!("{vendor}:{product}"))
}

fn service(name: &str) -> Option<u32> {
    let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return None;
        }
        let h = OpenServiceW(scm, wide.as_ptr(), SERVICE_QUERY_STATUS);
        let err = GetLastError();
        CloseServiceHandle(scm);
        if h.is_null() {
            return (err == ERROR_SERVICE_DOES_NOT_EXIST).then_some(0);
        }
        let mut status = SERVICE_STATUS::default();
        let ok = QueryServiceStatus(h, &mut status);
        CloseServiceHandle(h);
        (ok != 0).then_some(status.dwCurrentState)
    }
}

pub(crate) const CAM_EXES: [&str; 8] = [
    "nzxt cam.exe",
    "cam_helper.exe",
    "nzxt_cam.exe",
    "nzxtcam.exe",
    "nzxt cam helper.exe",
    "cam_elevation_helper.exe",
    "firmware-update.exe",
    "rvclib-fw-updater.exe",
];

/// Keep the instance ID inside the process. Configuration Manager consumes
/// this ID to retrieve the opaque interface path for this collection alone.
pub(crate) fn kraken_instance() -> anyhow::Result<Vec<u16>> {
    use anyhow::{Context, ensure};
    let ids = pnp().context("Inventaire PnP indisponible.")?;
    let mut matching = ids
        .iter()
        .filter(|id| id.starts_with(r"HID\VID_1E71&PID_170E\"));
    let id = matching.next().context("Kraken série X2 non connecté.")?;
    ensure!(
        matching.next().is_none(),
        "Plusieurs Kraken détectés. Association requise."
    );
    let aliases = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(format!(r"SYSTEM\CurrentControlSet\Enum\{id}"))
        .and_then(|k| k.get_value::<Vec<String>, _>("HardwareID"))
        .ok();
    ensure!(
        aliases.is_some_and(|ids| ids
            .iter()
            .any(|id| id.eq_ignore_ascii_case("HID_DEVICE_UP:FF00_U:0001"))),
        "Usage HID du Kraken non confirmé."
    );
    Ok(id.encode_utf16().chain([0]).collect())
}

fn versions() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (hkey, arch) in [
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, KEY_WOW64_64KEY),
        (HKEY_CURRENT_USER, KEY_WOW64_32KEY),
    ] {
        let Ok(uninstall) = RegKey::predef(hkey).open_subkey_with_flags(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
            KEY_READ | arch,
        ) else {
            continue;
        };
        for item in uninstall.enum_keys().flatten() {
            let Ok(key) = uninstall.open_subkey(item) else {
                continue;
            };
            let Some(name) = reg_text(&key, "DisplayName") else {
                continue;
            };
            if managers::recognized(&name) {
                let v = reg_text(&key, "DisplayVersion").unwrap_or_default();
                if !v.is_empty() || !out.contains_key(&name) {
                    out.insert(name, v);
                }
            }
        }
    }
    if let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(r"SOFTWARE\ASUS\AsusFanService", KEY_READ | KEY_WOW64_32KEY)
        && let Some(v) = reg_text(&key, "Version")
    {
        out.insert("AsusFanControlService".into(), v);
    }
    const PACKAGES: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
    if let Ok(apps) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(PACKAGES) {
        for pkg in apps.enum_keys().flatten() {
            let mut fields = pkg.split('_');
            let name = match fields.next() {
                Some("B9ECED6F.ArmouryCrate") => "Armoury Crate",
                Some("B9ECED6F.AURACreator") => "Aura Creator",
                _ => continue,
            };
            if let Some(v) = fields.next() {
                out.insert(name.into(), v.into());
            }
        }
    }
    out
}

fn conflicts(versions: &BTreeMap<String, String>) -> Vec<Value> {
    let names = crate::lighting::processes().ok();
    let mut rows = managers::detect(versions, names.as_ref(), service);
    let dynamic = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Lighting")
        .ok()
        .and_then(|k| k.get_value::<u32, _>("AmbientLightingEnabled").ok());
    if let Some(active) = dynamic {
        rows.push(json!({"id":"dynamic","name":"Éclairage dynamique Windows","running":active==1,"installed":true,
            "version":null,"confirmed":false,"known":true,"capabilities":["lighting"],"targets":["monitor","board","keyboard","mouse","dock"],
            "detail":"Vérifier la priorité des applications dans Paramètres Windows > Personnalisation > Éclairage dynamique."}));
    }
    rows
}

pub fn scan() -> Value {
    let mut warnings = vec![];
    let system = RegKey::predef(HKEY_LOCAL_MACHINE);
    let read = |path: &str, key: &str| {
        system
            .open_subkey(path)
            .ok()
            .and_then(|k| reg_text(&k, key))
            .unwrap_or_default()
    };
    let board = read(r"HARDWARE\DESCRIPTION\System\BIOS", "BaseBoardProduct");
    let maker = read(r"HARDWARE\DESCRIPTION\System\BIOS", "BaseBoardManufacturer");
    let known_board = board.eq_ignore_ascii_case("ROG STRIX B550-F GAMING")
        && maker.eq_ignore_ascii_case("ASUSTeK COMPUTER INC.");
    let cpu = read(
        r"HARDWARE\DESCRIPTION\System\CentralProcessor\0",
        "ProcessorNameString",
    );
    let os = sysinfo::System::long_os_version().unwrap_or_else(|| "Windows".into());
    let ids = pnp().unwrap_or_else(|| {
        warnings.push("Inventaire PnP indisponible.");
        vec![]
    });
    let mut screens = vec![];
    let mut gpu = String::new();
    let mut driver = None;
    let mut usb = BTreeSet::new();
    let mut hid = BTreeMap::<String, BTreeSet<String>>::new();
    for id in &ids {
        let key = || {
            system
                .open_subkey(format!(r"SYSTEM\CurrentControlSet\Enum\{id}"))
                .ok()
        };
        if id.starts_with("DISPLAY\\") {
            let name = key()
                .and_then(|k| k.open_subkey("Device Parameters").ok())
                .and_then(|k| k.get_raw_value("EDID").ok())
                .and_then(|v| monitor_name(&v.bytes));
            let pnp_id = id.split('\\').nth(1).unwrap_or_default();
            screens.push(json!({"model":name.as_deref().unwrap_or(pnp_id),"pnp":pnp_id,"edid":name.is_some()}));
        } else if id.starts_with("PCI\\") {
            if let Some(k) = key()
                && reg_text(&k, "ClassGUID").is_some_and(|s| {
                    s.eq_ignore_ascii_case("{4d36e968-e325-11ce-bfc1-08002be10318}")
                })
                && let Some(d) = reg_text(&k, "DeviceDesc")
            {
                let name = d.rsplit(';').next().unwrap_or_default();
                if gpu.is_empty() || name.contains("NVIDIA") {
                    gpu = name.into();
                    driver = reg_text(&k, "Driver").map(|class| {
                        read(
                            &format!(r"SYSTEM\CurrentControlSet\Control\Class\{class}"),
                            "DriverVersion",
                        )
                    });
                }
            }
        } else if id.starts_with(r"USB\VID_")
            && let Some(code) = product(id)
        {
            usb.insert(code);
        } else if id.starts_with(r"HID\VID_")
            && let Some(code) = product(id)
        {
            let interface = id
                .split('\\')
                .nth(1)
                .and_then(|s| s.split('&').find_map(|p| p.strip_prefix("MI_")))
                .unwrap_or("-");
            let set = hid.entry(code).or_default();
            if let Some(k) = key()
                && let Ok(hw) = k.get_value::<Vec<String>, _>("HardwareID")
            {
                for alias in hw {
                    if let Some(usage) = alias.strip_prefix("HID_DEVICE_UP:")
                        && usage.len() == 11
                    {
                        set.insert(format!("{interface}/{usage}"));
                    }
                }
            }
        }
    }
    let mut devices = vec![];
    let mut push = |id: &str, name: &str, kind: &str, code: &str, detail: &str, zones: &[&str]| {
        let connected = usb.contains(code);
        devices.push(json!({"id":id,"name":name,"kind":kind,"usb":connected.then_some(code),"hid":hid.contains_key(code),
            "interfaces":hid.get(code),"detail":detail,"zones":zones}));
    };
    let has_pg = screens.iter().any(|s| s["model"] == "PG32UCDMR");
    let pg_usb = hid
        .get("0B05:1C9B")
        .is_some_and(|c| c.contains("01/FF72_U:00A1"));
    if has_pg || usb.contains("0B05:1C9B") {
        let detail = match (has_pg, pg_usb) {
            (true, true) => {
                "EDID et interface USB Aura 01 confirmés. Éclairage indépendant de l’image."
            }
            (true, false) => "Écran détecté. Vérifier le câble USB de données et le KVM.",
            _ => "USB Aura présent. EDID du PG32UCDMR à confirmer.",
        };
        push(
            "monitor",
            "ASUS ROG Swift OLED PG32UCDMR",
            "display",
            "0B05:1C9B",
            detail,
            &["monitor"],
        );
    }
    if !board.is_empty() || usb.contains("0B05:1939") {
        push(
            "board",
            if board.is_empty() {
                "ASUS Aura"
            } else {
                &board
            },
            "motherboard",
            "0B05:1939",
            if usb.contains("0B05:1939") && known_board {
                "Contrôleur Aura détecté. Câblage des LED et des moteurs à identifier."
            } else if usb.contains("0B05:1939") {
                "Contrôleur Aura détecté. Modèle de carte non validé pour le pilotage direct."
            } else {
                "Aucun contrôleur Aura 1939 détecté."
            },
            if usb.contains("0B05:1939") && known_board {
                &["board"]
            } else {
                &[]
            },
        );
    }
    for (code, id, name, kind, detail, zones) in [
        (
            "1E71:170E",
            "kraken",
            "NZXT Kraken série X2",
            "cooler",
            "X42, X52, X62 ou X72. Pompe et canal ventilateurs partagé.",
            &["logo", "ring"][..],
        ),
        (
            "1532:02A6",
            "keyboard",
            "Razer Huntsman V3 Pro",
            "keyboard",
            "Éclairage USB direct dans Chroma.",
            &["keyboard"][..],
        ),
        (
            if usb.contains("1532:007C") {
                "1532:007C"
            } else {
                "1532:007D"
            },
            "mouse",
            "Razer DeathAdder V2 Pro",
            "mouse",
            "Éclairage USB direct dans Chroma.",
            &["mouse"][..],
        ),
        (
            "1532:007E",
            "dock",
            "Razer Mouse Dock",
            "dock",
            "Éclairage USB direct dans Chroma.",
            &["dock"][..],
        ),
        (
            "046D:0ABA",
            "headset",
            "Logitech PRO X Wireless",
            "audio",
            "Récepteur USB présent. Éclairage non établi.",
            &[][..],
        ),
    ] {
        if usb.contains(code) {
            push(id, name, kind, code, detail, zones);
        }
    }
    // Display unhandled peripherals without granting a writable zone or
    // disclosing the instance ID. One row per VID/PID, not per HID collection.
    for code in usb.iter().chain(hid.keys()) {
        if devices
            .iter()
            .any(|d| d["usb"] == *code || d["id"] == *code)
        {
            continue;
        }
        let Some(vendor) = managers::vendor(code) else {
            continue;
        };
        devices.push(json!({"id":code, "name":format!("{vendor} · {code}"),
            "kind":"unclassified", "usb":usb.contains(code).then_some(code), "hid":hid.contains_key(code),
            "detail":"Périphérique identifié par Windows. Commandes directes non validées.",
            "zones":[]}));
    }
    let mut mem = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    let ram = (unsafe { GlobalMemoryStatusEx(&mut mem) } != 0)
        .then(|| (mem.ullTotalPhys as f64 / 1073741824.).round());
    let versions = versions();
    let headers = if known_board {
        json!({"motor":[["CPU_FAN","CPU_OPT"],["CHA_FAN1"],["CHA_FAN2"],["CHA_FAN3"],["AIO_PUMP"]],
            "rgb_12v":["RGB_HEADER1","RGB_HEADER2"],"argb_5v":["ADD_GEN2"],"mapping_verified":false})
    } else {
        Value::Null
    };
    json!({"cpu":cpu,"board":board,"gpu":gpu,"gpu_driver":driver,"os":os,"ram_gb":ram,"dimms":dimms(),
        "devices":devices,"usb":usb,"displays":screens,"headers":headers,"hid":hid,"versions":versions,
        "conflicts":conflicts(&versions),"cam":profiles::cam(),"asus":profiles::asus(),"warnings":warnings})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edid_requires_valid_checksum_and_model() {
        let mut bytes = [0u8; 128];
        bytes[1..7].fill(255);
        bytes[57] = 0xff;
        bytes[75] = 0xfc;
        bytes[77..86].copy_from_slice(b"PG32UCDMR");
        bytes[127] = bytes.iter().copied().fold(0u8, u8::wrapping_sub);
        assert_eq!(monitor_name(&bytes).as_deref(), Some("PG32UCDMR"));
        bytes[9] = 1;
        assert!(monitor_name(&bytes).is_none());
        assert!(monitor_name(&bytes[..54]).is_none());
    }
    #[test]
    fn pnp_identifier_contains_no_instance() {
        assert_eq!(
            product(r"USB\VID_0B05&PID_1C9B&MI_01\private").as_deref(),
            Some("0B05:1C9B")
        );
        assert!(product(r"USB\VID_0B05&PID_A_ZZ").is_none());
    }
}
