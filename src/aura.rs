//! Les objets COM et les deux verrous HID vivent sur le même thread. Le SDK
//! n'énumère les appareils qu'une fois pour toute la session d'éclairage.
use crate::lighting::{Color, Target, device_lock, parse_color, processes};
use anyhow::{Context, Result, bail, ensure};
use hidapi::HidApi;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};
use windows::{
    Win32::System::{Com::*, Variant::VARIANT},
    core::{BSTR, GUID, IUnknown, Interface, PCWSTR},
};
use winreg::{RegKey, enums::HKEY_CLASSES_ROOT};

fn trace(step: &str) {
    if std::env::var_os("CHROMA_AURA_TRACE").is_some() {
        eprintln!("[Aura] {step}");
    }
}
const CLSID: GUID = GUID::from_u128(0x05921124_5057_483e_a037_e9497b523590);
const SDK2: GUID = GUID::from_u128(0xee69dbae_33ff_4e45_b378_01797a59852d);
const WARNING: &str = "Aura prend la main sur tout l’éclairage ASUS. À la libération, les effets par défaut des appareils Aura peuvent revenir.";
const BOARD: u32 = 0x10000;
const STRIP: u32 = 0x11000;
const DISPLAY: u32 = 0x30000;

fn installed() -> bool {
    let path = RegKey::predef(HKEY_CLASSES_ROOT)
        .open_subkey(r"CLSID\{05921124-5057-483E-A037-E9497B523590}\InprocServer32")
        .and_then(|k| k.get_value::<String, _>(""));
    let Some(programs) = std::env::var_os("ProgramFiles") else {
        return false;
    };
    let expected = std::path::PathBuf::from(programs).join(r"ASUS\AuraSDK\AuraSdk_x64.dll");
    path.is_ok_and(|p| {
        p.trim_matches('"')
            .eq_ignore_ascii_case(&expected.to_string_lossy())
    }) && expected.is_file()
}

fn service_ready() -> Result<()> {
    ensure!(installed(), "SDK Aura x64 non disponible.");
    let names = processes()?;
    ensure!(
        names.contains("lightingservice.exe"),
        "Le service ASUS LightingService n’est pas actif."
    );
    ensure!(
        ![
            "openrgb.exe",
            "signalrgb.exe",
            "signalrgbcore.exe",
            "whirlwindfx.exe",
            "auracreator.exe"
        ]
        .iter()
        .any(|name| names.contains(*name)),
        "Autre gestionnaire d’éclairage ouvert. Libérer le contrôle Aura."
    );
    Ok(())
}

struct Apartment;
impl Apartment {
    fn new() -> Result<Self> {
        // La classe Aura enregistrée prend en charge les deux modèles de thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? }
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

struct Object(IDispatch);
impl Object {
    fn member(&self, name: &'static str) -> Result<i32> {
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        let mut id = 0;
        // SAFETY: nom UTF-16 vivant, un seul résultat entier en sortie.
        unsafe {
            self.0
                .GetIDsOfNames(&GUID::zeroed(), &PCWSTR(wide.as_ptr()), 1, 0, &mut id)
        }
        .with_context(|| format!("Aura SDK, membre {name} absent."))?;
        Ok(id)
    }
    fn call(&self, name: &'static str, flags: DISPATCH_FLAGS, arg: Option<u32>) -> Result<VARIANT> {
        let id = self.member(name)?;
        let mut params = DISPPARAMS::default();
        let mut value = arg.map(VARIANT::from);
        if let Some(v) = value.as_mut() {
            params.cArgs = 1;
            params.rgvarg = v;
        }
        let mut property_put = -3;
        if flags == DISPATCH_PROPERTYPUT {
            params.cNamedArgs = 1;
            params.rgdispidNamedArgs = &mut property_put;
        }
        let mut out = VARIANT::default();
        // SAFETY: VARIANT et DISPPARAMS sont propriétaires sur ce thread et les
        // adresses des arguments sont stables jusqu'au retour d'Invoke.
        unsafe {
            self.0.Invoke(
                id,
                &GUID::zeroed(),
                0,
                flags,
                &params,
                Some(&mut out),
                None,
                None,
            )
        }
        .with_context(|| format!("Appel ASUS {name} refusé."))?;
        Ok(out)
    }
    fn object(&self, name: &'static str, flag: DISPATCH_FLAGS, arg: Option<u32>) -> Result<Self> {
        let v = self.call(name, flag, arg)?;
        let obj = IDispatch::try_from(&v).or_else(|_| IUnknown::try_from(&v)?.cast())?;
        Ok(Self(obj))
    }
    fn number(&self, name: &'static str) -> Result<u32> {
        Ok(u32::try_from(&self.call(
            name,
            DISPATCH_PROPERTYGET,
            None,
        )?)?)
    }
    fn item(&self, i: u32) -> Result<Self> {
        self.object("Item", DISPATCH_PROPERTYGET, Some(i))
    }
}

struct Sdk {
    obj: Object,
    acquired: bool,
}
impl Sdk {
    fn acquire() -> Result<Self> {
        let mut raw = std::ptr::null_mut();
        // SAFETY: les deux GUID sont ceux des interfaces publiées par ASUS.
        // IAuraSdk2 dérive d'IDispatch. QueryInterface transfère une référence
        // COM que le wrapper IDispatch possède et libère sur ce thread.
        trace("CoCreateInstance");
        let obj = unsafe {
            let sdk: IUnknown = CoCreateInstance(&CLSID, None, CLSCTX_INPROC_SERVER)?;
            sdk.query(&SDK2, &mut raw).ok()?;
            ensure!(!raw.is_null(), "IAuraSdk2 inaccessible.");
            Object(IDispatch::from_raw(raw))
        };
        trace("IAuraSdk2");
        obj.member("ReleaseControl")?;
        obj.member("Enumerate")?;
        trace("SwitchMode");
        obj.call("SwitchMode", DISPATCH_METHOD, None)?;
        trace("SwitchMode OK");
        Ok(Self {
            obj,
            acquired: true,
        })
    }
    fn release(&mut self) -> Result<()> {
        if self.acquired {
            self.obj.call("ReleaseControl", DISPATCH_METHOD, Some(0))?;
            self.acquired = false;
        }
        Ok(())
    }
    fn enumerate(&self, board: bool, display: bool) -> Result<Vec<Device>> {
        // Une seule énumération, telle que documentée dans le tutoriel ASUS.
        // L'énumération par type bloquait dès le premier appel sur la B550-F.
        trace("Enumerate 0");
        let list = self.obj.object("Enumerate", DISPATCH_METHOD, Some(0))?;
        let count = list.number("Count")?;
        ensure!(count <= 128, "Liste Aura incohérente.");
        let mut candidates = BTreeMap::new();
        for i in 0..count {
            let obj = list.item(i)?;
            add_candidate(&mut candidates, board, display, obj.number("Type")?, obj);
        }
        let mut out = Vec::new();
        for (kind, candidate) in candidates {
            let Some(obj) = candidate else { continue };
            if kind == DISPLAY {
                let name = BSTR::try_from(&obj.call("Name", DISPATCH_PROPERTYGET, None)?)?;
                if !is_pg32(&name.to_string()) {
                    continue;
                }
            }
            let lights = obj.object("Lights", DISPATCH_PROPERTYGET, None)?;
            let count = lights.number("Count")?;
            if !(1..=512).contains(&count) {
                continue;
            }
            let zone = if kind == DISPLAY { "monitor" } else { "board" };
            let title = match kind {
                BOARD => "ASUS B550-F",
                STRIP => "Ruban adressable ASUS",
                _ => "ASUS PG32UCDMR",
            };
            out.push(Device {
                obj,
                lights: (0..count).map(|i| lights.item(i)).collect::<Result<_>>()?,
                zone,
                title,
            });
        }
        Ok(out)
    }
}
impl Drop for Sdk {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

// Une deuxième entrée du même type rend la cible ambiguë pour toute la session.
fn add_candidate<T>(
    candidates: &mut BTreeMap<u32, Option<T>>,
    board: bool,
    display: bool,
    kind: u32,
    obj: T,
) {
    if matches!(kind, BOARD | STRIP) && board || kind == DISPLAY && display {
        candidates
            .entry(kind)
            .and_modify(|v| *v = None)
            .or_insert(Some(obj));
    }
}

fn is_pg32(name: &str) -> bool {
    name.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|s| s.eq_ignore_ascii_case("PG32UCDMR"))
}

struct Device {
    lights: Vec<Object>,
    obj: Object,
    zone: &'static str,
    title: &'static str,
}
impl Device {
    fn paint(&self, color: Color) -> Result<()> {
        if self.zone == "monitor" {
            // L'écran est débranchable à chaud, contrairement à la carte.
            Target::Monitor.find(&HidApi::new()?)?;
        }
        // IAuraRgbLight::Color, bits 0..7 rouge, 8..15 vert, 16..23 bleu.
        let [r, g, b] = color;
        let packed = u32::from_le_bytes([r, g, b, 0]);
        for led in &self.lights {
            led.call("Color", DISPATCH_PROPERTYPUT, Some(packed))?;
        }
        self.obj.call("Apply", DISPATCH_METHOD, None)?;
        Ok(())
    }
}

fn parse(req: &Value) -> Result<Vec<(String, Color)>> {
    let colors = req["colors"]
        .as_object()
        .context("Couleurs Aura absentes.")?;
    ensure!(!colors.is_empty(), "Aucune zone ASUS sélectionnée.");
    colors
        .iter()
        .map(|(zone, value)| {
            ensure!(
                matches!(zone.as_str(), "monitor" | "board"),
                "Zone non gérée par le SDK Aura."
            );
            Ok((zone.clone(), parse_color(value)?))
        })
        .collect()
}

fn status(devices: &[Device]) -> Value {
    let descriptions: Vec<_> = devices
        .iter()
        .map(|d| json!({"name":d.title,"zones":[d.zone],"lights":d.lights.len()}))
        .collect();
    json!({"ok":true,"active":true,"available":true,"devices":descriptions,"message":WARNING})
}
fn inactive() -> Value {
    json!({"ok":true,"active":false,"available":installed(),"devices":[],"message":WARNING})
}

fn apply(devices: &[Device], colors: Vec<(String, Color)>) -> Value {
    let mut results = Vec::new();
    let mut ok = true;
    for (zone, rgb) in colors {
        let color = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
        let selected: Vec<_> = devices.iter().filter(|d| d.zone == zone).collect();
        let (state, message) = if selected.is_empty() {
            (
                "blocked",
                "Cible absente ou non identifiée de manière unique dans Aura Sync.".to_owned(),
            )
        } else if let Err(e) = selected.iter().try_for_each(|d| d.paint(rgb)) {
            ("error", format!("{e} Envoi partiel possible."))
        } else {
            ("sent", "Couleur envoyée via ASUS Aura.".into())
        };
        ok &= state == "sent";
        results.push(
            json!({"zone":zone,"ok":state=="sent","color":color,"status":state,
            "message":message,"verified":false}),
        );
    }
    let mut response = status(devices);
    response["ok"] = json!(ok);
    response["results"] = json!(results);
    response
}

type Reply = mpsc::Sender<Result<Value>>;
enum Request {
    Apply(Vec<(String, Color)>, Reply),
    Stop(Reply),
}
struct Session {
    tx: Option<mpsc::Sender<Request>>,
    thread: thread::JoinHandle<()>,
    state: Value,
}
static SESSION: Mutex<Option<Session>> = Mutex::new(None);

impl Session {
    fn wait(&mut self, rx: mpsc::Receiver<Result<Value>>) -> Result<Value> {
        rx.recv_timeout(Duration::from_secs(3)).map_err(|_| {
            // Si le pilote revient tard, il libérera ses objets sans jouer
            // de couleurs en attente. Aucun second thread tant qu'il vit.
            self.tx.take();
            anyhow::anyhow!("Le SDK Aura ne répond pas. Si le problème persiste, relance Chroma et utilise l’accès USB.")
        })?
    }
}

fn worker(started: &Reply, rx: mpsc::Receiver<Request>) -> Result<()> {
    // Les mêmes mutex que les pilotes directs restent détenus pendant toute
    // la session, y compris si un autre processus lance la CLI.
    let _board = device_lock("B550Aura")?;
    let _display = device_lock("PG32Aura")?;
    service_ready()?;
    let api = HidApi::new().context("Vérification HID impossible.")?;
    let board = Target::Board.find(&api).is_ok();
    let display = Target::Monitor.find(&api).is_ok();
    drop(api);
    ensure!(
        board || display,
        "Aucune cible ASUS exacte. Aucune prise de contrôle."
    );
    let com = Apartment::new()?;
    let mut sdk = Sdk::acquire()?;
    let devices = sdk.enumerate(board, display)?;
    ensure!(
        !devices.is_empty(),
        "Aucune cible identifiée par Aura. Vérifier les modules ASUS et Aura Sync. Les effets par défaut peuvent revenir."
    );
    if started.send(Ok(status(&devices))).is_err() {
        return Ok(());
    }
    while let Ok(req) = rx.recv() {
        match req {
            Request::Apply(colors, reply) => {
                let result = service_ready().map(|_| apply(&devices, colors));
                let _ = reply.send(result);
            }
            Request::Stop(reply) => {
                drop(devices);
                let result = sdk.release().map(|_| {
                    let mut state = inactive();
                    state["message"] = json!(
                        "Contrôle rendu à ASUS. Vérifier les effets par défaut dans Aura Sync."
                    );
                    state
                });
                drop(sdk);
                drop(com);
                let _ = reply.send(result);
                break;
            }
        }
    }
    Ok(())
}

pub fn run(req: &Value) -> Result<Value> {
    let action = req["action"].as_str().context("Action Aura manquante.")?;
    if action != "aura.status" {
        ensure!(
            req["confirm"] == true,
            "Confirmer explicitement le contrôle des appareils Aura."
        );
    }
    let mut slot = SESSION
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Opération Aura en cours."))?;
    if slot.as_ref().is_some_and(|s| s.thread.is_finished()) {
        slot.take();
    }
    ensure!(
        slot.as_ref().is_none_or(|s| s.tx.is_some()),
        "Le SDK Aura ne répond pas. Libération en attente."
    );
    let (reply, rx) = mpsc::channel();
    match action {
        "aura.status" => Ok(slot
            .as_ref()
            .map(|s| s.state.clone())
            .unwrap_or_else(inactive)),
        "aura.start" => {
            if let Some(session) = slot.as_ref() {
                return Ok(session.state.clone());
            }
            let (tx, requests) = mpsc::channel();
            let thread = thread::Builder::new()
                .name("Chroma Aura SDK".into())
                .spawn(move || {
                    if let Err(err) = worker(&reply, requests) {
                        let _ = reply.send(Err(err));
                    }
                })?;
            let session = slot.insert(Session {
                tx: Some(tx),
                thread,
                state: Value::Null,
            });
            let state = session.wait(rx).inspect_err(|_| {
                session.tx.take();
            })?;
            session.state = state.clone();
            Ok(state)
        }
        "aura.apply" => {
            let colors = parse(req)?;
            let session = slot
                .as_mut()
                .context("Démarrer la session Aura dans la même application.")?;
            session
                .tx
                .as_ref()
                .context("Session Aura fermée.")?
                .send(Request::Apply(colors, reply))
                .map_err(|_| anyhow::anyhow!("Session Aura fermée."))?;
            session.wait(rx)
        }
        "aura.stop" => {
            let Some(session) = slot.as_mut() else {
                return Ok(inactive());
            };
            session
                .tx
                .take()
                .context("Session Aura interrompue.")?
                .send(Request::Stop(reply))
                .map_err(|_| anyhow::anyhow!("Session Aura interrompue."))?;
            let state = session.wait(rx)?;
            slot.take();
            Ok(state)
        }
        _ => bail!("Action Aura inconnue."),
    }
}

pub fn shutdown() {
    let _ = run(&json!({"action":"aura.stop","confirm":true}));
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_unique_devices_with_matching_hid_identity() {
        let mut candidates = BTreeMap::new();
        for kind in [BOARD, STRIP, DISPLAY, 0x20000, 0x90000] {
            add_candidate(&mut candidates, true, false, kind, kind);
        }
        assert_eq!(
            candidates,
            BTreeMap::from([(BOARD, Some(BOARD)), (STRIP, Some(STRIP))])
        );
        for _ in 0..2 {
            add_candidate(&mut candidates, true, false, STRIP, STRIP);
        }
        assert_eq!(candidates[&STRIP], None);
        let mut monitor = BTreeMap::new();
        for kind in [BOARD, STRIP, DISPLAY] {
            add_candidate(&mut monitor, false, true, kind, kind);
        }
        assert_eq!(monitor, BTreeMap::from([(DISPLAY, Some(DISPLAY))]));
    }

    #[test]
    fn failed_session_disconnects_pending_requests() {
        let (tx, requests) = mpsc::channel();
        let mut session = Session {
            tx: Some(tx),
            state: Value::Null,
            thread: thread::spawn(move || assert!(requests.recv().is_err())),
        };
        let (reply, rx) = mpsc::channel();
        drop(reply);
        assert!(session.wait(rx).is_err());
        assert!(session.tx.is_none());
        session.thread.join().unwrap();
    }

    #[test]
    fn no_implicit_takeover() {
        for a in ["aura.start", "aura.stop", "aura.apply"] {
            assert!(run(&json!({"action":a})).is_err());
        }
        assert!(parse(&json!({"colors":{"logo":"#000000"}})).is_err());
        assert!(parse(&json!({"colors":{"board":"#000000","monitor":"#a900ff"}})).is_ok());
    }
    #[test]
    fn model_validation_and_disconnected_device() {
        assert!(!is_pg32("PG32UCDM"));
        assert!(is_pg32("ASUS ROG Swift PG32UCDMR"));
        assert!(!is_pg32("PG32UCDMR2"));
        let response = apply(&[], vec![("monitor".to_owned(), [0xa9, 0, 0xff])]);
        assert_eq!(response["ok"], false);
        assert_eq!(response["results"][0]["status"], "blocked");
    }
}
