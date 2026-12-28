//! Les réglages d'image sont limités à FEATURES. Le module front sépare
//! le témoin et la télécommande du menu des commandes RVB à l'arrière.
pub mod front;
use crate::lighting::{device_lock, processes};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Devices::Display::*,
    Foundation::{HANDLE, LPARAM, RECT},
    Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW},
};

const MODEL: &str = "PG32UCDMR";
const FEATURES: [(u8, &str, &str); 6] = [
    (0x10, "brightness", "Luminosité"),
    (0x12, "contrast", "Contraste"),
    (0x14, "temperature", "Température de couleur"),
    (0x16, "red", "Gain rouge"),
    (0x18, "green", "Gain vert"),
    (0x1a, "blue", "Gain bleu"),
];

fn text(data: &[u16]) -> String {
    let len = data.iter().position(|&n| n == 0).unwrap_or(data.len());
    String::from_utf16_lossy(&data[..len])
}

fn matches_model(path: &str, name: &str) -> bool {
    path.to_ascii_uppercase()
        .starts_with(r"\\?\DISPLAY#AUSAA08#")
        && name
            .split_whitespace()
            .any(|word| word.eq_ignore_ascii_case(MODEL))
}

#[derive(Debug, PartialEq, Eq)]
struct Route {
    path: String,
    gdi_name: String,
    advanced_color: Option<bool>,
}

// Réconcilier la cible EDID avec le nom GDI sur lequel sera ouvert le descripteur.
// En mode clone un nom GDI peut correspondre à deux moniteurs, donc refus.
fn route() -> Result<Route> {
    let mut paths_n = 0;
    let mut modes_n = 0;
    let mut found = None;
    let mut names = Vec::new();
    // SAFETY: tableaux dimensionnés d'après Windows, transmis avec leurs longueurs.
    // Les structures DisplayConfig ont l'en-tête à l'offset zéro et le bon type.
    unsafe {
        ensure!(
            GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths_n, &mut modes_n) == 0
                && (1..=128).contains(&paths_n)
                && (1..=512).contains(&modes_n),
            "Configuration vidéo indisponible."
        );
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); paths_n as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); modes_n as usize];
        ensure!(
            QueryDisplayConfig(
                QDC_ONLY_ACTIVE_PATHS,
                &mut paths_n,
                paths.as_mut_ptr(),
                &mut modes_n,
                modes.as_mut_ptr(),
                null_mut()
            ) == 0,
            "Configuration des écrans modifiée. Relancer la détection."
        );
        for path in paths.into_iter().take(paths_n as usize) {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                },
                ..Default::default()
            };
            ensure!(
                DisplayConfigGetDeviceInfo(&mut source.header) == 0,
                "Source vidéo non identifiable."
            );
            let gdi_name = text(&source.viewGdiDeviceName);
            names.push(gdi_name.clone());
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut target.header) != 0 {
                continue;
            }
            let device_path = text(&target.monitorDevicePath);
            if !matches_model(&device_path, &text(&target.monitorFriendlyDeviceName)) {
                continue;
            }
            ensure!(
                found.is_none(),
                "Plusieurs PG32UCDMR actifs. Impossible de choisir sans ambiguïté."
            );
            let mut color = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                    size: size_of::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>() as u32,
                    adapterId: path.targetInfo.adapterId,
                    id: path.targetInfo.id,
                },
                ..Default::default()
            };
            let advanced_color = (DisplayConfigGetDeviceInfo(&mut color.header) == 0)
                .then_some(color.Anonymous.value & 2 != 0);
            found = Some(Route {
                path: device_path,
                gdi_name,
                advanced_color,
            });
        }
    }
    let found =
        found.context("PG32UCDMR actif non identifié par son nom et son identifiant EDID.")?;
    ensure!(
        names.iter().filter(|n| **n == found.gdi_name).count() == 1,
        "Affichage dupliqué. Impossible d'isoler le PG32UCDMR."
    );
    Ok(found)
}

struct Lookup<'a> {
    name: &'a str,
    handle: HMONITOR,
    matches: usize,
}

unsafe extern "system" fn collect(mon: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> i32 {
    // SAFETY: l'appel synchrone EnumDisplayMonitors reçoit l'adresse de Lookup.
    let lookup = unsafe { &mut *(data as *mut Lookup<'_>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(mon, &mut info.monitorInfo) } != 0
        && text(&info.szDevice) == lookup.name
    {
        lookup.matches += 1;
        lookup.handle = mon;
    }
    1
}

struct Physical(HANDLE);
impl Drop for Physical {
    fn drop(&mut self) {
        // SAFETY: descripteur physique unique acquis dans Physical::open.
        unsafe {
            DestroyPhysicalMonitor(self.0);
        }
    }
}

impl Physical {
    fn open(route: &Route) -> Result<Self> {
        let mut result = Lookup {
            name: &route.gdi_name,
            handle: null_mut(),
            matches: 0,
        };
        let mut n = 0;
        let mut item = PHYSICAL_MONITOR::default();
        // SAFETY: EnumDisplayMonitors finit avant que result ne sorte de portée.
        // On exige une cible physique unique avant de renseigner la structure.
        unsafe {
            ensure!(
                EnumDisplayMonitors(
                    null_mut(),
                    null(),
                    Some(collect),
                    std::ptr::addr_of_mut!(result) as LPARAM
                ) != 0
                    && result.matches == 1,
                "Correspondance du moniteur ambiguë."
            );
            ensure!(
                GetNumberOfPhysicalMonitorsFromHMONITOR(result.handle, &mut n) != 0 && n == 1,
                "La cible Windows ne correspond pas à un seul écran physique."
            );
            ensure!(
                GetPhysicalMonitorsFromHMONITOR(result.handle, 1, &mut item) != 0,
                "Impossible d'ouvrir l'écran physique."
            );
        }
        Ok(Self(item.hPhysicalMonitor))
    }

    fn capabilities(&self) -> Result<BTreeMap<u8, Vec<u8>>> {
        let mut size = 0;
        // SAFETY: taille bornée, mémoire allouée pour toute la réponse.
        unsafe {
            ensure!(
                GetCapabilitiesStringLength(self.0, &mut size) != 0 && (1..=16384).contains(&size),
                "DDC/CI indisponible. Vérifier DDC/CI dans le menu du PG32UCDMR."
            );
            let mut buf = vec![0; size as usize];
            ensure!(
                CapabilitiesRequestAndCapabilitiesReply(self.0, buf.as_mut_ptr(), size) != 0,
                "Lecture des capacités DDC/CI impossible."
            );
            let end = buf.iter().position(|&v| v == 0).unwrap_or(buf.len());
            capabilities(std::str::from_utf8(&buf[..end]).context("Format DDC/CI invalide.")?)
        }
    }

    fn read(&self, code: u8) -> Option<(u32, u32)> {
        let (mut value, mut max, mut kind) = (0, 0, 0);
        // SAFETY: les trois pointeurs restent valides jusqu'au retour.
        let ok = unsafe {
            GetVCPFeatureAndVCPFeatureReply(self.0, code, &mut kind, &mut value, &mut max)
        };
        (ok != 0 && kind == MC_SET_PARAMETER).then_some((value, max))
    }
}

// Liste vcp(...) de la chaîne de capacités MCCS. Seules les valeurs déclarées
// entre parenthèses sont recevables pour un contrôle à choix discrets.
fn capabilities(raw: &str) -> Result<BTreeMap<u8, Vec<u8>>> {
    fn hex(input: &mut &str) -> Result<u8> {
        let token = input.get(..2).context("Code VCP incomplet.")?;
        let value = u8::from_str_radix(token, 16).context("Code VCP invalide.")?;
        *input = input[2..].trim_start();
        Ok(value)
    }
    let raw = raw.to_ascii_lowercase();
    let (_, mut input) = raw
        .split_once("vcp(")
        .context("Aucune capacité VCP publiée.")?;
    input = input.trim_start();
    let mut out = BTreeMap::new();
    while !input.starts_with(')') {
        let code = hex(&mut input)?;
        let mut values = Vec::new();
        if let Some(tail) = input.strip_prefix('(') {
            input = tail.trim_start();
            while !input.starts_with(')') {
                values.push(hex(&mut input)?);
            }
            input = input[1..].trim_start();
        }
        ensure!(out.insert(code, values).is_none(), "Code VCP en double.");
    }
    Ok(out)
}

fn temperature(code: u8) -> Option<&'static str> {
    match code {
        1 => Some("sRGB"),
        2 => Some("Natif"),
        3 => Some("4 000 K"),
        4 => Some("5 000 K"),
        5 => Some("6 500 K"),
        6 => Some("7 500 K"),
        7 => Some("8 200 K"),
        8 => Some("9 300 K"),
        9 => Some("10 000 K"),
        11 => Some("Utilisateur"),
        _ => None,
    }
}

#[derive(Debug)]
struct Control {
    code: u8,
    id: &'static str,
    label: &'static str,
    value: u32,
    max: u32,
    options: Vec<u8>,
    writable: bool,
}

impl Control {
    fn validate(&self, wanted: u32) -> Result<()> {
        ensure!(
            self.writable,
            "Réglage verrouillé. Vérifier le mode d'image et les autres gestionnaires."
        );
        if self.code == 0x14 {
            ensure!(
                self.options.iter().any(|v| u32::from(*v) == wanted),
                "Préréglage non déclaré par ce moniteur."
            );
        } else {
            ensure!(wanted <= self.max, "Valeur hors limites du moniteur.");
        }
        Ok(())
    }
    fn describe(&self) -> Value {
        let options: Vec<_> = self
            .options
            .iter()
            .map(|n| json!({"value":n,"label":temperature(*n)}))
            .collect();
        json!({"id":self.id,"label":self.label,"value":self.value,"min":0,"max":self.max,
               "options":options,"writable":self.writable})
    }
}

fn inspect(
    caps: &BTreeMap<u8, Vec<u8>>,
    allowed: bool,
    read: impl Fn(u8) -> Option<(u32, u32)>,
) -> Vec<Control> {
    let mut user_mode = false;
    let mut controls = Vec::new();
    for (code, id, label) in FEATURES {
        let Some(values) = caps.get(&code) else {
            continue;
        };
        let Some((value, max)) = read(code) else {
            continue;
        };
        let mut options = Vec::new();
        let writable = if code == 0x14 {
            options = values
                .iter()
                .copied()
                .filter(|n| temperature(*n).is_some())
                .collect();
            user_mode = value == 11 && options.contains(&11);
            allowed && options.iter().any(|v| u32::from(*v) == value)
        } else {
            if max == 0 || max > 65535 || value > max {
                continue;
            }
            allowed && values.is_empty() && (code < 0x16 || user_mode)
        };
        controls.push(Control {
            code,
            id,
            label,
            value,
            max,
            options,
            writable,
        });
    }
    controls
}

fn conflicts() -> Result<Vec<&'static str>> {
    let executable_names = processes()?;
    Ok([
        ("ASUS DisplayWidget", "displaywidget"),
        ("Twinkle Tray", "twinkle tray"),
        ("Monitorian", "monitorian"),
        ("ControlMyMonitor", "controlmymonitor"),
        ("ASUS DisplayWidget", "asusdisplaywidget"),
    ]
    .into_iter()
    .filter_map(|(label, prefix)| {
        executable_names
            .iter()
            .any(|n| n.starts_with(prefix))
            .then_some(label)
    })
    .collect())
}

fn perform(change: Option<(&str, u32)>) -> Result<Value> {
    let _guard = device_lock("PG32Image")?;
    let original = route()?;
    let dev = Physical::open(&original)?;
    ensure!(
        route()? == original,
        "Moniteur ou mode vidéo modifié. Réessayer."
    );
    let caps = dev.capabilities()?;
    // Inventaire uniquement. La présence d'un code propriétaire ne renseigne
    // ni sa fonction ni une plage d'écriture. Ne pas interroger ces codes.
    let advertised: Vec<_> = caps.keys().map(|k| format!("{k:02X}")).collect();
    let conflicts = conflicts()?;
    let allowed = original.advanced_color == Some(false) && conflicts.is_empty();
    let mut controls = inspect(&caps, allowed, |code| dev.read(code));
    let mut ok = !controls.is_empty();
    let mut message = match original.advanced_color {
        Some(true) => "HDR ou couleurs avancées actifs. Réglages d’image verrouillés.",
        None => "État HDR inconnu. Lecture seule.",
        _ if !conflicts.is_empty() => "Un autre gestionnaire d’image est ouvert. Lecture seule.",
        _ if !ok => "Aucun réglage DDC/CI compatible ne répond.",
        _ => "Valeurs lues sur l’écran. Les gains RVB nécessitent le préréglage Utilisateur.",
    }
    .to_owned();
    let mut verified = None;
    let mut previous = None;
    let mut sent = false;
    if let Some((id, wanted)) = change {
        let c = controls
            .iter()
            .find(|c| c.id == id)
            .context("Réglage indisponible sur ce moniteur.")?;
        c.validate(wanted)?;
        let code = c.code;
        previous = Some(c.value);
        if wanted == c.value {
            verified = Some(true);
            message = "Valeur déjà appliquée. Aucune écriture.".into();
        } else {
            ensure!(
                route()? == original && self::conflicts()?.is_empty(),
                "Mode d’écran ou gestionnaire modifié. Relancer la lecture."
            );
            ensure!(
                dev.read(code) == Some((c.value, c.max)),
                "Le réglage a changé. Relancer la lecture."
            );
            // SAFETY: seul chemin d'écriture. Code tiré de FEATURES, identité,
            // mode SDR, capacités, bornes et valeur antérieure vérifiés.
            ensure!(
                unsafe { SetVCPFeature(dev.0, code, wanted) } != 0,
                "Écriture DDC/CI refusée. Relire le réglage."
            );
            sent = true;
            std::thread::sleep(std::time::Duration::from_millis(100));
            let still_same = route().is_ok_and(|r| r == original);
            controls = if still_same {
                inspect(&caps, allowed, |code| dev.read(code))
            } else {
                Vec::new()
            };
            ok = controls.iter().any(|c| c.code == code && c.value == wanted);
            verified = Some(ok);
            message = if ok {
                "Valeur relue et confirmée par le moniteur."
            } else {
                "Envoyée, à confirmer. Actualiser les valeurs de l’écran."
            }
            .into();
        }
    }
    let controls = controls.iter().map(Control::describe).collect::<Vec<_>>();
    Ok(
        json!({"ok":ok,"monitor":MODEL,"controls":controls,"conflicts":conflicts,
        "advancedColor":original.advanced_color,"message":message,"verified":verified,
        "previous":previous,"sent":sent,"advertised_vcp":advertised}),
    )
}

pub fn run(req: &Value) -> Result<Value> {
    let change = match req["action"].as_str() {
        Some("display.read") => None,
        Some("display.set") => {
            ensure!(
                req["confirm"] == true,
                "Confirmer explicitement le changement d'image."
            );
            let id = req["control"]
                .as_str()
                .context("Nom de réglage manquant.")?;
            ensure!(
                FEATURES.iter().any(|f| f.1 == id),
                "Réglage d'écran non autorisé."
            );
            let wanted = req["value"]
                .as_u64()
                .filter(|v| *v <= 65535)
                .context("Valeur entière attendue.")?;
            Some((id, wanted as u32))
        }
        _ => bail!("Action image inconnue."),
    };
    match perform(change) {
        Ok(result) => Ok(result),
        Err(e) => Ok(
            json!({"ok":false,"monitor":MODEL,"controls":[],"conflicts":[],
            "message":e.to_string(),"verified":false,"sent":false}),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_model_required() {
        let pg = r"\\?\DISPLAY#AUSAA08#000";
        assert!(matches_model(pg, "ASUS PG32UCDMR"));
        assert!(!matches_model(pg, "PG32UCDM"));
        assert!(!matches_model(r"\\?\DISPLAY#ACI24A5#000", "PG32UCDMR"));
        assert!(!matches_model(r"\\?\DISPLAY#AUSAA08A#000", "PG32UCDMR"));
    }
    #[test]
    fn caps_must_be_well_formed() {
        for bad in ["", "(vcp(10", "vcp(10 10)", "vcp(14(0b 02)", "vcp(14(Z9))"] {
            assert!(capabilities(bad).is_err());
        }
    }
    #[test]
    fn no_ddc_for_unknown_or_unconfirmed_control() {
        for req in [
            json!({"action":"display.set","control":"brightness","value":33}),
            json!({"action":"display.set","control":"source","value":1,"confirm":true}),
            json!({"action":"display.set","control":"red","value":-1,"confirm":true}),
            json!({"action":"display.set","control":"blue","value":65536,"confirm":true}),
        ] {
            assert!(run(&req).is_err());
        }
    }
    #[test]
    fn allow_only_reported_and_readable_controls() {
        let caps =
            capabilities("(prot(monitor)vcp(02 10 12 14(04 05 0B EE) 16 60 D6)type(lcd))").unwrap();
        let fake = |code| match code {
            0x10 => Some((63, 100)),
            0x12 => None,
            0x14 => Some((5, 0)),
            0x16 => Some((80, 100)),
            _ => panic!("Lecture non autorisée"),
        };
        let c = inspect(&caps, true, fake);
        assert_eq!(c.len(), 3);
        assert!(c[0].validate(101).is_err());
        assert!(c[0].validate(60).is_ok());
        assert!(c[1].validate(11).is_ok());
        assert!(c[1].validate(0xee).is_err());
        assert!(c[1].validate(8).is_err());
        assert!(!c[2].writable);
        assert!(inspect(&caps, false, fake).iter().all(|c| !c.writable));
    }
}
