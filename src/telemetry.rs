//! No fan control, USB output reports, WMI scripts or privileged driver here.
//! Unavailable measurements always carry null and a per-key explanation.
use anyhow::{Context, Result, bail, ensure};
use libloading::os::windows::Library;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    ffi::c_void,
    ptr::{null, null_mut},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::{
    Win32::{
        Devices::DeviceAndDriverInstallation::*,
        Foundation::*,
        Storage::FileSystem::*,
        System::{
            IO::*, LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32, Power::*, Services::*,
            SystemInformation::*, Threading::*,
        },
    },
    core::GUID,
};

#[derive(Clone, Copy)]
struct Ticks {
    idle: u64,
    total: u64,
}
fn ticks() -> Option<Ticks> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    let t = |v: FILETIME| ((v.dwHighDateTime as u64) << 32) | v.dwLowDateTime as u64;
    Some(Ticks {
        idle: t(idle),
        total: t(kernel).checked_add(t(user))?,
    })
}
fn load_between(start: Ticks, end: Ticks) -> Option<f64> {
    let total = end.total.checked_sub(start.total)?;
    let idle = end.idle.checked_sub(start.idle)?;
    if total == 0 {
        return None;
    }
    Some((1000. * total.checked_sub(idle)? as f64 / total as f64).round() / 10.)
}
fn cpu_load() -> Option<f64> {
    static PREV: Mutex<Option<(Instant, Ticks)>> = Mutex::new(None);
    let mut prev = PREV.lock().ok()?;
    let start = match *prev {
        Some((t, last)) if t.elapsed() < Duration::from_secs(10) => last,
        _ => {
            // A one-shot CLI invocation also needs a real measurement interval.
            let t = ticks()?;
            std::thread::sleep(Duration::from_millis(120));
            t
        }
    };
    let end = ticks()?;
    *prev = Some((Instant::now(), end));
    load_between(start, end)
}

fn cpu_clock() -> Option<u32> {
    let count = unsafe { GetActiveProcessorCount(ALL_PROCESSOR_GROUPS) } as usize;
    if !(1..=4096).contains(&count) {
        return None;
    }
    let mut data = vec![PROCESSOR_POWER_INFORMATION::default(); count];
    if unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            null(),
            0,
            data.as_mut_ptr().cast(),
            size_of_val(data.as_slice()) as u32,
        )
    } != 0
    {
        return None;
    }
    let mhz = data.iter().map(|p| p.CurrentMhz as u64).sum::<u64>() / count as u64;
    (mhz > 0).then_some(mhz as u32)
}

fn memory(out: &mut Value) {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return;
    }
    let gib = |bytes: u64| (100. * bytes as f64 / 1073741824.).round() / 100.;
    out["ram_total"] = json!(gib(status.ullTotalPhys));
    out["ram_used"] = json!(gib(status.ullTotalPhys.saturating_sub(status.ullAvailPhys)));
    out["ram_load"] = json!(status.dwMemoryLoad);
}

// NVML ABI from NVIDIA's nvml.h. Whitelist query functions only. The library
// remains loaded for the life of this process, including concurrent samples.
type Device = *mut c_void;
type Init = unsafe extern "C" fn() -> i32;
type ByIndex = unsafe extern "C" fn(u32, *mut Device) -> i32;
type Scalar = unsafe extern "C" fn(Device, *mut u32) -> i32;
type Indexed = unsafe extern "C" fn(Device, u32, *mut u32) -> i32;
#[repr(C)]
#[derive(Default)]
struct Utilization {
    gpu: u32,
    memory: u32,
}
#[repr(C)]
struct FanSpeed {
    version: u32,
    fan: u32,
    speed: u32,
}
type UtilQuery = unsafe extern "C" fn(Device, *mut Utilization) -> i32;
type FanQuery = unsafe extern "C" fn(Device, *mut FanSpeed) -> i32;

pub(crate) fn nvml() -> Option<&'static Library> {
    static NVML: OnceLock<Option<Library>> = OnceLock::new();
    NVML.get_or_init(|| unsafe {
        let lib = Library::load_with_flags("nvml.dll", LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        if lib.get::<Init>(b"nvmlInit_v2\0").ok()?() != 0 {
            return None;
        }
        Some(lib)
    })
    .as_ref()
}

pub(crate) enum GpuRead {
    Full,
    Temperature,
}

pub(crate) fn gpu(out: &mut Value, read: GpuRead) -> Option<()> {
    let lib = nvml()?;
    let mut dev = null_mut();
    // SAFETY: all symbols are matched to their NVML prototypes above. Query
    // results are consumed only on NVML_SUCCESS and never reused after errors.
    unsafe {
        if lib
            .get::<ByIndex>(b"nvmlDeviceGetHandleByIndex_v2\0")
            .ok()?(0, &mut dev)
            != 0
            || dev.is_null()
        {
            return None;
        }
        let scalar = |symbol: &[u8]| -> Option<u32> {
            let mut n = 0;
            (lib.get::<Scalar>(symbol).ok()?(dev, &mut n) == 0).then_some(n)
        };
        let indexed = |symbol: &[u8], index: u32| -> Option<u32> {
            let mut n = 0;
            (lib.get::<Indexed>(symbol).ok()?(dev, index, &mut n) == 0).then_some(n)
        };
        out["gpu_temp"] = json!(indexed(b"nvmlDeviceGetTemperature\0", 0));
        if matches!(read, GpuRead::Temperature) {
            return Some(());
        }
        out["gpu_clock"] = json!(indexed(b"nvmlDeviceGetClockInfo\0", 0));
        out["gpu_memory_clock"] = json!(indexed(b"nvmlDeviceGetClockInfo\0", 2));
        out["gpu_power"] = json!(scalar(b"nvmlDeviceGetPowerUsage\0").map(|mw| mw as f64 / 1000.));
        out["gpu_fan"] = json!(scalar(b"nvmlDeviceGetFanSpeed\0"));
        let mut u = Utilization::default();
        if let Ok(query) = lib.get::<UtilQuery>(b"nvmlDeviceGetUtilizationRates\0")
            && query(dev, &mut u) == 0
        {
            out["gpu_load"] = json!(u.gpu);
            out["gpu_memory_load"] = json!(u.memory);
        }
        if let Some(count) = scalar(b"nvmlDeviceGetNumFans\0").filter(|n| *n <= 16) {
            let rpm = lib.get::<FanQuery>(b"nvmlDeviceGetFanSpeedRPM\0").ok();
            let fans:Vec<_>=(0..count).map(|i|{
                let mut info=FanSpeed{version:(1<<24)|size_of::<FanSpeed>() as u32,fan:i,speed:0};
                let speed=rpm.as_ref().and_then(|f|(f(dev,&mut info)==0).then_some(info.speed));
                json!({"index":i,"percent":indexed(b"nvmlDeviceGetFanSpeed_v2\0",i),"target_rpm":speed})
            }).collect();
            out["gpu_fans"] = json!(fans);
        }
    }
    Some(())
}

const HID_GUID: GUID = GUID::from_u128(0x4d1e55b2_f16f_11cf_88cb_001111000030);
pub(crate) fn kraken_path() -> Result<Vec<u16>> {
    let instance = crate::inventory::kraken_instance()?;
    let mut len = 0;
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    ensure!(
        unsafe {
            CM_Get_Device_Interface_List_SizeW(&mut len, &HID_GUID, instance.as_ptr(), flags)
        } == CR_SUCCESS
            && (1..=4_194_304).contains(&len),
        "Inventaire HID indisponible."
    );
    let mut buf = vec![0u16; len as usize];
    ensure!(
        unsafe {
            CM_Get_Device_Interface_ListW(
                &HID_GUID,
                instance.as_ptr(),
                buf.as_mut_ptr(),
                len,
                flags,
            )
        } == CR_SUCCESS,
        "Liste HID modifiée. Nouvelle lecture au prochain relevé."
    );
    let mut paths = buf.split(|v| *v == 0).take_while(|s| !s.is_empty());
    let mut path = paths
        .next()
        .context("Kraken série X2 non connecté.")?
        .to_vec();
    ensure!(
        paths.next().is_none(),
        "Plusieurs Kraken détectés. Association requise."
    );
    path.push(0);
    Ok(path)
}
struct OwnedHandle(HANDLE);
impl Drop for OwnedHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

// Automatic reads never grant a lease. Only an explicit GUI request starts
// the stricter per-session continuity checks used by the CAM watchdog.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CamService {
    Absent,
    Stopped,
    Running(u32),
}

// Only the dashboard/CLI can listen alongside CAM. Explicit probes, the
// watchdog and thermal control keep the original exclusive contract.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum KrakenRead {
    Passive,
    Exclusive,
}

const CAM_CLIENTS: [&str; 5] = [
    "nzxt cam.exe",
    "cam_helper.exe",
    "nzxt_cam.exe",
    "nzxtcam.exe",
    "nzxt cam helper.exe",
];

#[derive(Clone, Copy, PartialEq, Eq)]
struct KrakenEnvironment {
    service: CamService,
    clients: [bool; CAM_CLIENTS.len()],
}

impl KrakenRead {
    fn share_mode(self) -> u32 {
        match self {
            // This grants the other handles permission to keep reading and
            // writing. Our own handle only requests GENERIC_READ.
            Self::Passive => FILE_SHARE_READ | FILE_SHARE_WRITE,
            Self::Exclusive => 0,
        }
    }

    fn check_managers(self, mut names: BTreeSet<String>) -> Result<[bool; CAM_CLIENTS.len()]> {
        ensure!(!names.is_empty(), "Liste des gestionnaires indisponible.");
        let clients = CAM_CLIENTS.map(|name| names.remove(name));
        // Never allow firmware updaters, installers, elevation helpers or
        // competing controllers, including during a shared observation.
        ensure!(
            names.is_empty() || crate::lease::cam_clear(&names),
            "Mise à jour, accès avancé ou autre gestionnaire détecté. Lecture Kraken suspendue."
        );
        ensure!(
            self == Self::Passive || !clients.contains(&true),
            "Accès exclusif au Kraken indisponible tant que NZXT CAM est actif."
        );
        Ok(clients)
    }

    fn environment(self) -> Result<KrakenEnvironment> {
        Ok(KrakenEnvironment {
            service: service_identity()?,
            clients: self.check_managers(crate::lighting::processes()?)?,
        })
    }
}

#[derive(Clone)]
struct KrakenLease {
    path: Vec<u16>,
    firmware: String,
    service: CamService,
    tick: u64,
}

impl KrakenLease {
    fn validate(&self, path: &[u16], service: CamService, tick: u64) -> Result<()> {
        ensure!(
            tick.checked_sub(self.tick).is_some_and(|age| age < 15_000),
            "Plus de 15 s sans relevé. Relancer le suivi après vérification."
        );
        ensure!(
            self.service == service && self.path == path,
            "État de CAMService ou identité du Kraken modifié."
        );
        Ok(())
    }

    fn validate_next(&self, next: &Self) -> Result<()> {
        self.validate(&next.path, next.service, next.tick)?;
        ensure!(
            self.firmware == next.firmware,
            "Micrologiciel du Kraken modifié."
        );
        Ok(())
    }
}

#[derive(Clone)]
enum WatchState {
    Automatic,
    Starting,
    Watching(KrakenLease),
    Stopped(String),
}

impl WatchState {
    fn previous(&self) -> Result<Option<&KrakenLease>> {
        match self {
            Self::Starting => bail!("Vérification de la lecture exclusive en cours."),
            Self::Watching(session) => Ok(Some(session)),
            // Une perte de suivi révoque le prêt, pas les mesures passives.
            Self::Automatic | Self::Stopped(_) => Ok(None),
        }
    }
}

struct Watch {
    generation: u64,
    state: WatchState,
}

impl Watch {
    const fn new() -> Self {
        Self {
            generation: 0,
            state: WatchState::Automatic,
        }
    }

    fn change(&mut self, state: WatchState) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.state = state;
        self.generation
    }

    fn describe(&self, value: &mut Value) {
        value["kraken_auto"] = json!(matches!(
            self.state,
            WatchState::Automatic | WatchState::Stopped(_)
        ));
        value["kraken_watching"] = json!(matches!(self.state, WatchState::Watching(_)));
        value["kraken_watch_message"] = json!(match &self.state {
            WatchState::Automatic if value["kraken_cam_active"] == true =>
                "Lecture USB partagée avec NZXT CAM.",
            WatchState::Automatic => "Lecture USB automatique du Kraken.",
            WatchState::Starting => "Vérification de la lecture exclusive…",
            WatchState::Watching(_) =>
                "Suivi du Kraken actif pour cette session, en lecture seule.",
            WatchState::Stopped(reason) => reason.as_str(),
        });
    }

    fn complete(
        &mut self,
        generation: u64,
        observation: Result<(Value, KrakenLease)>,
    ) -> Result<Value> {
        // Never re-arm after an intervening cancellation, even when a pending
        // HID read succeeded. No lock is held during the hardware operation.
        ensure!(
            generation == self.generation,
            "Session de lecture interrompue."
        );
        let starting = matches!(self.state, WatchState::Starting);
        let checked = observation.and_then(|(value, next)| {
            if starting || matches!(self.state, WatchState::Watching(_)) {
                ensure!(
                    value["exclusive"] == true,
                    "Le suivi du Kraken exige une mesure exclusive."
                );
            }
            if let WatchState::Watching(old) = &self.state {
                old.validate_next(&next)?
            }
            Ok((value, next))
        });
        match checked {
            Ok((mut value, next)) => {
                if starting || matches!(self.state, WatchState::Watching(_)) {
                    self.change(WatchState::Watching(next));
                } else if matches!(self.state, WatchState::Stopped(_)) {
                    self.change(WatchState::Automatic);
                }
                self.describe(&mut value);
                value["kraken_online"] = json!(true);
                Ok(value)
            }
            Err(error) => {
                if starting || matches!(self.state, WatchState::Watching(_)) {
                    self.change(WatchState::Stopped(format!("Suivi interrompu. {error}")));
                }
                Err(error)
            }
        }
    }
}

static WATCH: Mutex<Watch> = Mutex::new(Watch::new());

fn watch_state() -> std::sync::MutexGuard<'static, Watch> {
    WATCH.lock().unwrap_or_else(|e| {
        let mut state = e.into_inner();
        state.change(WatchState::Stopped(
            "État du suivi incertain. Redémarrer Chroma.".into(),
        ));
        state
    })
}

/// GUI only. The first exclusive read must succeed in this process.
pub fn kraken_watch(req: &Value) -> Result<Value> {
    ensure!(
        req["confirm"] == true,
        "Confirmer le suivi du Kraken pour cette session."
    );
    let generation = {
        let mut watch = watch_state();
        ensure!(
            !matches!(watch.state, WatchState::Starting | WatchState::Watching(_)),
            "Le suivi du Kraken est déjà actif ou en cours de démarrage."
        );
        watch.change(WatchState::Starting)
    };
    let result = checked_observation(KrakenRead::Exclusive, None);
    watch_state().complete(generation, result)
}

pub fn kraken_unwatch() -> Value {
    let mut watch = watch_state();
    watch.change(WatchState::Automatic);
    let mut result = json!({"ok":true});
    watch.describe(&mut result);
    result
}

fn kraken(mode: KrakenRead) -> Result<Value> {
    let (generation, state) = {
        let w = watch_state();
        (w.generation, w.state.clone())
    };
    let previous = state.previous()?;
    let mode = if previous.is_some() {
        KrakenRead::Exclusive
    } else {
        mode
    };
    let result = checked_observation(mode, previous);
    watch_state().complete(generation, result)
}

pub(crate) fn service_identity() -> Result<CamService> {
    let name: Vec<_> = "CAMService\0".encode_utf16().collect();
    // SAFETY: only status access requested. Close both handles before returning.
    unsafe {
        let mgr = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        ensure!(!mgr.is_null(), "État du gestionnaire de services inconnu.");
        let svc = OpenServiceW(mgr, name.as_ptr(), SERVICE_QUERY_STATUS);
        let err = GetLastError();
        CloseServiceHandle(mgr);
        if svc.is_null() {
            ensure!(
                err == ERROR_SERVICE_DOES_NOT_EXIST,
                "État de CAMService inconnu."
            );
            return Ok(CamService::Absent);
        }
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut required = 0;
        let ok = QueryServiceStatusEx(
            svc,
            SC_STATUS_PROCESS_INFO,
            (&raw mut status).cast(),
            size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut required,
        );
        CloseServiceHandle(svc);
        ensure!(ok != 0, "État de CAMService inconnu.");
        match status.dwCurrentState {
            SERVICE_RUNNING if status.dwProcessId != 0 => {
                Ok(CamService::Running(status.dwProcessId))
            }
            SERVICE_STOPPED => Ok(CamService::Stopped),
            _ => bail!("CAMService en transition. Attendre la fin de l’opération."),
        }
    }
}

/// One confirmed observation, never used by polling or lighting. The service
/// alone may remain online. A sharing violation is final, with no fallback.
pub fn kraken_probe(req: &Value) -> Result<Value> {
    ensure!(
        req["confirm"] == true,
        "Confirmer le relevé ponctuel du Kraken."
    );
    checked_observation(KrakenRead::Exclusive, None).map(|(result, _)| result)
}

// All paths check the exact collection and competing managers under the
// interprocess lock. Hotplug, a service transition or a change in CAM's
// active components invalidate the observation, even for passive telemetry.
fn checked_observation(
    mode: KrakenRead,
    previous: Option<&KrakenLease>,
) -> Result<(Value, KrakenLease)> {
    let _guard = crate::lighting::kraken_lock()?;
    let path = kraken_path()?;
    let before = mode.environment()?;
    if let Some(previous) = previous {
        previous.validate(&path, before.service, unsafe { GetTickCount64() })?;
    }
    let observation = read_status(&path, mode)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    ensure!(
        path == kraken_path()?,
        "Identité du Kraken modifiée pendant le relevé."
    );
    finish_observation(observation, stamp, path, mode, before, mode.environment()?)
}

fn finish_observation(
    mut observation: Value,
    stamp: u64,
    path: Vec<u16>,
    mode: KrakenRead,
    before: KrakenEnvironment,
    current: KrakenEnvironment,
) -> Result<(Value, KrakenLease)> {
    ensure!(
        before == current,
        "État de CAM ou de CAMService modifié pendant le relevé."
    );
    let service = before.service;
    observation["ok"] = json!(true);
    observation["exclusive"] = json!(mode == KrakenRead::Exclusive);
    observation["kraken_shared"] = json!(mode == KrakenRead::Passive);
    observation["kraken_cam_active"] = json!(before.clients.contains(&true));
    observation["cam_service_active"] = json!(matches!(service, CamService::Running(_)));
    observation["hardware_write"] = json!(false);
    observation["timestamp"] = json!(stamp);
    let firmware = observation["firmware"]
        .as_str()
        .context("Micrologiciel inconnu.")?
        .to_owned();
    let lease = KrakenLease {
        service,
        path,
        firmware,
        tick: unsafe { GetTickCount64() },
    };
    Ok((observation, lease))
}

/// Read a spontaneous status report, with no initialization, feature report,
/// control transfer, write access or change to the HID driver's input queues.
fn read_status(path: &[u16], mode: KrakenRead) -> Result<Value> {
    ensure!(
        path.len() > 1 && path.last() == Some(&0),
        "Chemin HID invalide."
    );
    let mut bytes = [0u8; 65];
    let mut len = 0;
    // SAFETY: the UTF-16 path is NUL terminated. Neither the buffer nor the
    // OVERLAPPED structure may be freed while Windows has a pending read.
    unsafe {
        let h = CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            mode.share_mode(),
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OVERLAPPED,
            null_mut(),
        );
        if h == INVALID_HANDLE_VALUE {
            let err = GetLastError();
            if mode == KrakenRead::Passive {
                if err == ERROR_SHARING_VIOLATION {
                    bail!(
                        "Un autre logiciel réserve le Kraken en exclusivité. Lecture partagée impossible."
                    );
                }
                bail!("Windows refuse la lecture USB du Kraken (erreur {err}).");
            }
            bail!(
                "Lecture exclusive du Kraken refusée ou interface occupée (Windows {err}). Aucun autre mode tenté."
            );
        }
        let file = OwnedHandle(h);
        let event = CreateEventW(null(), 1, 0, null());
        ensure!(!event.is_null(), "Événement de lecture indisponible.");
        let ready = OwnedHandle(event);
        let mut op = OVERLAPPED {
            hEvent: ready.0,
            ..Default::default()
        };
        let started = Instant::now();
        // CAM can cause unrelated input reports between two periodic 04s.
        // Bound both the number of reports and the total duration, not each read.
        for _ in 0..32 {
            let remaining = Duration::from_millis(1100)
                .saturating_sub(started.elapsed())
                .as_millis() as u32;
            ensure!(
                remaining > 0,
                "Aucune trame Kraken dans le délai de lecture."
            );
            if ReadFile(
                file.0,
                bytes.as_mut_ptr(),
                bytes.len() as u32,
                null_mut(),
                &mut op,
            ) == 0
            {
                ensure!(
                    GetLastError() == ERROR_IO_PENDING,
                    "Lecture Kraken refusée."
                );
                if WaitForSingleObject(ready.0, remaining) != WAIT_OBJECT_0 {
                    CancelIoEx(file.0, &op);
                    GetOverlappedResult(file.0, &op, &mut len, 1);
                    bail!("Aucune trame Kraken dans le délai de lecture.");
                }
            }
            ensure!(
                GetOverlappedResult(file.0, &op, &mut len, 0) != 0 && (len as usize) <= bytes.len(),
                "Interruption du relevé Kraken."
            );
            let report = &bytes[..len as usize];
            if report.first() == Some(&4) || report.starts_with(&[0, 4]) {
                return decode_kraken(report);
            }
            ensure!(
                ResetEvent(ready.0) != 0,
                "Événement de lecture Kraken indisponible."
            );
            op = OVERLAPPED {
                hEvent: ready.0,
                ..Default::default()
            };
        }
    }
    bail!("Aucune trame d’état Kraken 04 reconnue.")
}

pub(crate) fn decode_kraken(report: &[u8]) -> Result<Value> {
    // Windows prepends a zero report ID for unnumbered HID input.
    let data = match report {
        [0, rest @ ..] if (15..=64).contains(&rest.len()) => rest,
        data if (15..=65).contains(&data.len()) => data,
        _ => bail!("Longueur de trame Kraken inattendue."),
    };
    ensure!(
        data[0] == 4 && data[1] <= 100 && data[2] <= 9 && data[11] != 0 && data[11] != 255,
        "Trame Kraken invalide."
    );
    let fan = u16::from_be_bytes([data[3], data[4]]);
    let pump = u16::from_be_bytes([data[5], data[6]]);
    ensure!(
        fan != u16::MAX && pump != u16::MAX,
        "Vitesse Kraken indisponible."
    );
    let firmware = if data[11] >= 5 {
        format!("{}.{}", data[11], data[14])
    } else {
        format!(
            "{}.{}.{}",
            data[11],
            u16::from_be_bytes([data[12], data[13]]),
            data[14]
        )
    };
    Ok(json!({"liquid_temp":data[1] as f64+data[2] as f64/10.,
        "fan_rpm":fan,"pump_rpm":pump,"firmware":firmware}))
}

pub(crate) fn liquid_for_control() -> Value {
    kraken(KrakenRead::Exclusive)
        .map(|sample| sample["liquid_temp"].clone())
        .unwrap_or_default()
}

pub fn sample() -> Value {
    let mut out =
        json!({"cpu_temp":null,"cpu_load":cpu_load(),"cpu_clock":cpu_clock(),"reasons":{}});
    crate::cooling::board_sample(&mut out);
    memory(&mut out);
    let gpu_reason = if gpu(&mut out, GpuRead::Full).is_some() {
        "Donnée indisponible sur ce pilote NVIDIA."
    } else {
        "NVML ou GPU NVIDIA indisponible."
    };
    let reason = match kraken(KrakenRead::Passive) {
        Ok(report) => {
            // Copy the watch flags attached to this exact reading. A new
            // session may already have started since the lock was released.
            for key in [
                "liquid_temp",
                "pump_rpm",
                "fan_rpm",
                "firmware",
                "cam_service_active",
                "kraken_shared",
                "kraken_cam_active",
                "kraken_online",
                "kraken_auto",
                "kraken_watching",
                "kraken_watch_message",
            ] {
                out[key] = report[key].clone();
            }
            String::new()
        }
        Err(e) => {
            watch_state().describe(&mut out);
            out["kraken_online"] = json!(false);
            out["cam_service_active"] = Value::Null;
            out["kraken_shared"] = Value::Null;
            out["kraken_cam_active"] = Value::Null;
            out["kraken_watch_message"] = json!(e.to_string());
            e.to_string()
        }
    };
    for (keys, why) in [
        (
            &["cpu_load", "cpu_clock", "ram_load", "ram_total", "ram_used"][..],
            "Compteur Windows indisponible.",
        ),
        (
            &[
                "gpu_load",
                "gpu_clock",
                "gpu_memory_clock",
                "gpu_memory_load",
                "gpu_temp",
                "gpu_fan",
                "gpu_fans",
                "gpu_power",
            ][..],
            gpu_reason,
        ),
        (
            &["liquid_temp", "pump_rpm", "fan_rpm", "firmware"][..],
            reason.as_str(),
        ),
    ] {
        for &key in keys {
            if out[key].is_null() {
                out[key] = Value::Null;
                out["reasons"][key] = json!(why);
            }
        }
    }
    out["timestamp"] = json!(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "Nécessite un unique Kraken série X2. Vérifie uniquement les métadonnées PnP."]
    fn resolve_kraken_without_opening_it() {
        let path = kraken_path().expect("Interface Kraken non identifiée");
        assert!(path.len() > 1 && path.last() == Some(&0));
    }
    #[test]
    fn no_false_zero_on_counter_reset() {
        let start = Ticks {
            idle: 300,
            total: 500,
        };
        assert_eq!(
            load_between(
                start,
                Ticks {
                    idle: 375,
                    total: 600
                }
            ),
            Some(25.0)
        );
        assert!(load_between(start, start).is_none());
        assert!(
            load_between(
                start,
                Ticks {
                    idle: 0,
                    total: 100
                }
            )
            .is_none()
        );
    }
    #[test]
    fn probe_must_be_confirmed_and_cannot_race_a_helper() {
        // Early rejection only, never opens a device.
        assert!(kraken_probe(&json!({"confirm":"true"})).is_err());
        assert!(kraken_probe(&json!({})).is_err());
        assert_eq!(KrakenRead::Exclusive.share_mode(), 0);
        for process in crate::inventory::CAM_EXES {
            assert!(
                KrakenRead::Exclusive
                    .check_managers(names(&[process]))
                    .is_err()
            );
        }
        assert!(
            KrakenRead::Exclusive
                .check_managers(names(&["service.exe"]))
                .is_ok()
        );
    }

    fn names(exes: &[&str]) -> BTreeSet<String> {
        exes.iter().map(|name| name.to_string()).collect()
    }

    fn environment(service: CamService, exes: &[&str]) -> KrakenEnvironment {
        KrakenEnvironment {
            service,
            clients: KrakenRead::Passive.check_managers(names(exes)).unwrap(),
        }
    }

    #[test]
    fn passive_reader_allows_cam_but_not_its_updaters_or_other_controllers() {
        assert_eq!(
            KrakenRead::Passive.share_mode(),
            FILE_SHARE_READ | FILE_SHARE_WRITE
        );
        for client in CAM_CLIENTS {
            let active = KrakenRead::Passive
                .check_managers(names(&[client]))
                .unwrap();
            assert!(active.contains(&true));
        }
        assert!(KrakenRead::Passive.check_managers(BTreeSet::new()).is_err());
        for process in [
            "cam_elevation_helper.exe",
            "firmware-update.exe",
            "rvclib-fw-updater.exe",
            "nzxt cam update.exe",
            "nzxtsetup.exe",
            "uninstall nzxt cam.exe",
            "krakendriver.exe",
            "liquidctl.exe",
            "openrgb.exe",
            "fancontrol.exe",
            "signalrgbcore.exe",
        ] {
            assert!(
                KrakenRead::Passive
                    .check_managers(names(&["nzxt cam.exe", "cam_helper.exe", process]))
                    .is_err(),
                "{process}"
            );
        }
    }

    #[test]
    fn passive_cam_sample_requires_stable_clients_and_cannot_arm_a_watch() {
        let service = CamService::Running(800);
        let clients = environment(service, &["nzxt cam.exe", "cam_helper.exe", "service.exe"]);
        let raw = [4, 31, 4, 3, 241, 8, 107, 0, 0, 0, 0, 6, 0, 0, 2];
        let read = |current| {
            finish_observation(
                decode_kraken(&raw).unwrap(),
                10,
                vec![1, 0],
                KrakenRead::Passive,
                clients,
                current,
            )
        };
        assert!(read(environment(service, &["service.exe"])).is_err());
        assert!(read(environment(service, &["nzxt cam.exe", "service.exe"])).is_err());
        let mut w = Watch::new();
        let report = w.complete(w.generation, read(clients)).unwrap();
        assert_eq!(report["hardware_write"], false);
        assert_eq!(report["exclusive"], false);
        assert_eq!(report["kraken_shared"], true);
        assert_eq!(report["kraken_cam_active"], true);
        assert_eq!(report["kraken_watching"], false);
        assert_eq!(report["liquid_temp"], 31.4);
        assert_eq!(report["pump_rpm"], 2155);
        assert_eq!(report["fan_rpm"], 1009);
        for state in [WatchState::Starting, WatchState::Watching(lease(50))] {
            let g = w.change(state);
            assert!(w.complete(g, read(clients)).is_err());
            assert!(matches!(w.state, WatchState::Stopped(_)));
        }
    }
    #[test]
    fn automatic_samples_need_no_lease_or_cam_and_recover_after_a_lost_read() {
        let mut w = Watch::new();
        let raw = [4, 31, 4, 3, 241, 8, 107, 0, 0, 0, 0, 6, 0, 0, 2];
        for service in [
            CamService::Running(800),
            CamService::Absent,
            CamService::Stopped,
        ] {
            assert!(w.state.previous().unwrap().is_none());
            let current = environment(service, &["rustcorechroma.exe"]);
            let sample = finish_observation(
                decode_kraken(&raw).unwrap(),
                10,
                vec![1, 0],
                KrakenRead::Passive,
                current,
                current,
            );
            let report = w.complete(w.generation, sample).unwrap();
            assert_eq!(report["kraken_auto"], true);
            assert_eq!(report["kraken_watching"], false);
            assert_eq!(report["kraken_online"], true);
            assert_eq!(
                report["cam_service_active"],
                matches!(service, CamService::Running(_))
            );
            assert_eq!(report["hardware_write"], false);
            assert_eq!(report["exclusive"], false);
            assert_eq!(report["kraken_cam_active"], false);
            assert_eq!(report["liquid_temp"], 31.4);
            assert_eq!(report["fan_rpm"], 1009);
            assert_eq!(report["pump_rpm"], 2155);
            assert_eq!(report["firmware"], "6.2");
            let lost = finish_observation(
                decode_kraken(&raw).unwrap(),
                20,
                vec![1, 0],
                KrakenRead::Passive,
                current,
                environment(CamService::Running(801), &["rustcorechroma.exe"]),
            );
            assert!(w.complete(w.generation, lost).is_err());
            assert!(matches!(w.state, WatchState::Automatic));
        }
    }
    fn lease(tick: u64) -> KrakenLease {
        KrakenLease {
            path: vec![31, 47, 0],
            firmware: "6.2".into(),
            service: CamService::Running(800),
            tick,
        }
    }

    #[test]
    fn session_needs_a_confirmed_and_successful_first_observation() {
        assert!(kraken_watch(&json!({"confirm":"true"})).is_err());
        assert!(kraken_watch(&json!({})).is_err());
        let mut w = Watch::new();
        let g = w.change(WatchState::Starting);
        assert!(w.state.previous().is_err());
        assert!(w.complete(g, Err(anyhow::anyhow!("occupé"))).is_err());
        assert!(matches!(w.state, WatchState::Stopped(_)));
        let g = w.change(WatchState::Starting);
        let report = w
            .complete(g, Ok((json!({"ok":true, "exclusive":true}), lease(10))))
            .unwrap();
        assert_eq!(report["kraken_watching"], true);
        assert_eq!(report["kraken_auto"], false);
        assert!(!report.to_string().contains("800"));
        let report = w
            .complete(w.generation, Ok((json!({"exclusive":true}), lease(3010))))
            .unwrap();
        assert_eq!(report["kraken_watching"], true);
    }
    #[test]
    fn watch_revokes_on_identity_change_sleep_or_read_failure() {
        let mut samples = vec![lease(15_500), lease(100)];
        let mut changed = lease(1_500);
        changed.service = CamService::Running(801);
        samples.push(changed);
        let mut changed = lease(1_500);
        changed.service = CamService::Stopped;
        samples.push(changed);
        let mut changed = lease(1_500);
        changed.path = vec![9, 1, 0];
        samples.push(changed);
        let mut changed = lease(1_500);
        changed.firmware = "6.3".into();
        samples.push(changed);
        let mut w = Watch::new();
        for sample in samples {
            let g = w.change(WatchState::Watching(lease(500)));
            assert!(
                w.complete(g, Ok((json!({"exclusive":true}), sample)))
                    .is_err()
            );
            assert!(matches!(w.state, WatchState::Stopped(_)));
        }
        let g = w.change(WatchState::Watching(lease(500)));
        assert!(
            w.complete(g, Err(anyhow::anyhow!("Lecture interrompue")))
                .is_err()
        );
        assert!(matches!(w.state, WatchState::Stopped(_)));
        assert!(w.state.previous().unwrap().is_none());
        let report = w
            .complete(w.generation, Ok((json!({}), lease(2000))))
            .unwrap();
        assert_eq!(report["kraken_auto"], true);
        assert_eq!(report["kraken_watching"], false);
    }

    #[test]
    fn pending_read_must_not_reenable_a_cancelled_session() {
        let mut w = Watch::new();
        let g = w.change(WatchState::Starting);
        w.change(WatchState::Automatic);
        assert!(w.complete(g, Ok((json!({}), lease(300)))).is_err());
        assert!(matches!(w.state, WatchState::Automatic));
    }
    #[test]
    fn decode_spontaneous_report_with_windows_prefix() {
        let mut data = [0u8; 65];
        data[1..8].copy_from_slice(&[0x04, 31, 9, 3, 232, 7, 208]);
        data[12..16].copy_from_slice(&[6, 0, 0, 2]);
        let status = decode_kraken(&data).unwrap();
        assert_eq!(
            status,
            json!({"liquid_temp":31.9,"fan_rpm":1000,"pump_rpm":2000,"firmware":"6.2"})
        );
        assert_eq!(decode_kraken(&data[1..]).unwrap(), status);
        assert_eq!(decode_kraken(&data[1..16]).unwrap(), status);
        data[1] = 0x05;
        assert!(decode_kraken(&data).is_err());
        data[1] = 0x04;
        assert!(decode_kraken(&data[..12]).is_err());
        data[3] = 11;
        assert!(decode_kraken(&data).is_err());
        assert!(decode_kraken(&[0; 64]).is_err());
    }
}
