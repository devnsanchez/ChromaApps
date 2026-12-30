//! ASUS B550-F via the installed AXSP 5 and FanControlService 2 type libraries.
//! Never start a stopped service, change the BIOS, or write a fixed PWM value.
//! A temporary four-point curve retains the controller's high-temperature ramp.
use super::Channel;
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    ptr::null,
    sync::Mutex,
    time::{Duration, Instant},
};
use windows::{
    Win32::System::{Com::*, Variant::VARIANT},
    core::{BSTR, GUID, IUnknown, Interface, PCWSTR},
};
use windows_sys::Win32::System::Services::*;
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};

const HM: GUID = GUID::from_u128(0x2627f8be_4482_4081_bc62_8a12ca24bdf8);
const FAN: GUID = GUID::from_u128(0x14083c53_b8e7_48e4_9320_811f3478c4a4);
const BOARD: &str = "ROG STRIX B550-F GAMING";
#[derive(Debug)]
pub(super) struct AccessDenied(&'static str);
impl std::fmt::Display for AccessDenied {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "Windows refuse l’accès à {} (0x80070005).", self.0)
    }
}
impl std::error::Error for AccessDenied {}
const PORTS: [Channel; 5] = [
    Channel::Cpu,
    Channel::Cha1,
    Channel::Cha2,
    Channel::Cha3,
    Channel::Aio,
];

struct Apartment;
impl Apartment {
    fn new() -> Result<Self> {
        // SAFETY: all proxies stay on this thread until before CoUninitialize.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

fn service_state(service: &str) -> Result<bool> {
    let wide: Vec<_> = service.encode_utf16().chain([0]).collect();
    // SAFETY: local read-only handles are closed on each path.
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            bail!(
                "Impossible de vérifier le service {service}. {}",
                std::io::Error::last_os_error()
            );
        }
        let handle = OpenServiceW(scm, wide.as_ptr(), SERVICE_QUERY_STATUS);
        let error = std::io::Error::last_os_error();
        CloseServiceHandle(scm);
        if handle.is_null() {
            if error.raw_os_error()
                == Some(windows_sys::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST as i32)
            {
                return Ok(false);
            }
            bail!("Service {service} inaccessible. {error}");
        }
        let mut status = SERVICE_STATUS::default();
        let ok = QueryServiceStatus(handle, &mut status);
        let error = std::io::Error::last_os_error();
        CloseServiceHandle(handle);
        ensure!(ok != 0, "État du service {service} indisponible. {error}");
        match status.dwCurrentState {
            SERVICE_RUNNING => Ok(true),
            SERVICE_STOPPED => Ok(false),
            _ => bail!("Service {service} en transition."),
        }
    }
}
pub(super) fn service_running() -> Result<bool> {
    service_state("AsusFanControlService")
}

struct Object(IDispatch);
impl Object {
    fn open(clsid: GUID) -> Result<Self> {
        let name = if clsid == FAN {
            "AsusFanControlService"
        } else {
            "asComSvc"
        };
        let board: String = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS")?
            .get_value("BaseBoardProduct")?;
        ensure!(
            board.trim().eq_ignore_ascii_case(BOARD),
            "Carte mère ASUS non reconnue."
        );
        ensure!(service_state(name)?, "Service {name} inactif.");
        // SAFETY: fixed CLSIDs of the two ASUS out-of-process servers. No DLL
        // specified by the caller is ever loaded into the supervised process.
        let raw = unsafe {
            CoCreateInstance(
                &clsid,
                None,
                CLSCTX_LOCAL_SERVER | CLSCTX_ACTIVATE_32_BIT_SERVER,
            )
        }
        .map_err(|e| {
            if e.code().0 as u32 == 0x80070005 {
                anyhow::Error::new(AccessDenied(name))
            } else {
                anyhow::anyhow!("Interface ASUS {name} indisponible. {e}")
            }
        })?;
        Ok(Self(raw))
    }

    fn member(&self, name: &str) -> Result<i32> {
        let wide: Vec<_> = name.encode_utf16().chain([0]).collect();
        let mut id = 0;
        // SAFETY: one live NUL-terminated name and one destination.
        unsafe {
            self.0
                .GetIDsOfNames(&GUID::zeroed(), &PCWSTR(wide.as_ptr()), 1, 0, &mut id)
        }
        .map_err(|e| anyhow::anyhow!("Propriété ASUS {name} inaccessible. {e}"))?;
        Ok(id)
    }

    fn call(&self, name: &str, flags: DISPATCH_FLAGS, mut arg: Option<VARIANT>) -> Result<VARIANT> {
        let id = self.member(name)?;
        let mut args = DISPPARAMS::default();
        if let Some(value) = &mut arg {
            args.rgvarg = value;
            args.cArgs = 1;
        }
        let mut out = VARIANT::default();
        // SAFETY: the single optional argument and return
        // VARIANT all outlive this synchronous call.
        unsafe {
            self.0.Invoke(
                id,
                &GUID::zeroed(),
                0,
                flags,
                &args,
                Some(&mut out),
                None,
                None,
            )
        }
        .map_err(|e| anyhow::anyhow!("ASUS a refusé {name}. {e}"))?;
        Ok(out)
    }

    fn get(&self, name: &str) -> Result<VARIANT> {
        self.call(name, DISPATCH_PROPERTYGET, None)
    }

    fn object(&self, name: &str, index: Option<i32>) -> Result<Self> {
        let v = self.call(name, DISPATCH_PROPERTYGET, index.map(VARIANT::from))?;
        Ok(Self(
            IDispatch::try_from(&v).or_else(|_| IUnknown::try_from(&v)?.cast())?,
        ))
    }

    fn number(&self, name: &str) -> Result<u32> {
        let value = self.get(name)?;
        ensure!(!value.is_empty(), "Donnée ASUS absente.");
        Ok(u32::try_from(&value)?)
    }

    fn name(&self) -> Result<String> {
        Ok(BSTR::try_from(&self.get("Name")?)?.to_string())
    }

    fn items(&self, max: u32) -> Result<Vec<Self>> {
        let count = self.number("Count")?;
        ensure!(
            (1..=max).contains(&count),
            "Nombre d’éléments ASUS inattendu."
        );
        (0..count)
            .map(|i| self.object("Item", Some(i as i32)))
            .collect()
    }
}

fn key(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn rpm_key(name: &str) -> Option<&'static str> {
    let name = key(name);
    match name.trim_end_matches("speed").trim_end_matches("rpm") {
        "cpufan" | "cpufan1" => Some("cpu_rpm"),
        "cpuopt" | "cpuoptfan" | "cpuoptional" | "cpuoptionalfan" => Some("cpu_opt_rpm"),
        "chafan1" | "chassisfan1" => Some("cha1_rpm"),
        "chafan2" | "chassisfan2" => Some("cha2_rpm"),
        "chafan3" | "chassisfan3" => Some("cha3_rpm"),
        "aiopump" | "aiopumpfan" => Some("aio_rpm"),
        _ => None,
    }
}

fn cpu_temp(raw: u32) -> Option<f64> {
    match raw {
        10..=125 => Some(raw as f64),
        // ATK0110 temperature values are in tenths of a degree. Reject the
        // common 0xff sentinel and never guess a Kelvin or voltage conversion.
        200..=1250 if raw != 255 => Some(raw as f64 / 10.),
        _ => None,
    }
}

fn record(out: &mut Value, id: u32, name: &str, raw: u32) {
    // When AXSP preserves ATK0110 type bits, also check the sensor's
    // family. Never interpret a CPU voltage as a temperature.
    // https://github.com/torvalds/linux/blob/master/drivers/hwmon/asus_atk0110.c
    let family = (id >> 16) & 0xff;
    if matches!(family, 0 | 3)
        && matches!(
            key(name).as_str(),
            "cpu"
                | "cputemp"
                | "cputemperature"
                | "cpupackage"
                | "cpupackagetemperature"
                | "cputctltdie"
        )
    {
        if let Some(temp) = cpu_temp(raw) {
            out["cpu_temp"] = json!(out["cpu_temp"].as_f64().unwrap_or_default().max(temp));
        }
    } else if matches!(family, 0 | 4)
        && let Some(field) = rpm_key(name)
        && raw <= 20_000
    {
        out[field] = json!(raw);
    }
}

fn read_sensors(out: &mut Value) -> Result<()> {
    let provider = Object::open(HM)?;
    provider.call("Refresh", DISPATCH_METHOD, None)?;
    for sensor in provider.object("Sensors", None)?.items(256)? {
        if let (Ok(id), Ok(name), Ok(value)) =
            (sensor.number("id"), sensor.name(), sensor.number("current"))
        {
            record(out, id, &name, value);
        }
    }
    Ok(())
}

fn control_id(channel: Channel) -> Result<usize> {
    PORTS
        .iter()
        .position(|c| *c == channel)
        .context("Ce canal ne dépend pas du contrôleur ASUS.")
}

fn matches_control(index: usize, id: u32, name: &str) -> bool {
    let labels = ["cpu_rpm", "cha1_rpm", "cha2_rpm", "cha3_rpm", "aio_rpm"];
    // FanInfo.data declares separate control indices and sensor name IDs.
    index < PORTS.len()
        && rpm_key(name) == Some(labels[index])
        && (id == index as u32 || id == [0, 2, 3, 4, 12][index])
}

fn control(manager: &Object, channel: Channel) -> Result<Object> {
    let i = control_id(channel)?;
    let controls = manager.object("Controls", None)?;
    // Missing headers can compact the collection. Never mistake its ordinal
    // for the ASUS control ID, and reject an ambiguous name or ID.
    let mut matched = None;
    for fan in controls.items(16)? {
        if matches_control(i, fan.number("Id")?, &fan.name()?) {
            ensure!(
                matched.is_none(),
                "Plusieurs contrôles ASUS portent le nom de cette prise."
            );
            matched = Some(fan);
        }
    }
    matched.context("Prise ASUS absente ou identifiant et nom discordants.")
}

fn cpu_fallback() -> Result<f64> {
    let manager = Object::open(FAN)?;
    let _cpu = control(&manager, Channel::Cpu)?;
    cpu_reading(&manager)
}

fn cpu_reading(manager: &Object) -> Result<f64> {
    let v = manager.call(
        "AIFanCpuTemperature",
        DISPATCH_PROPERTYGET,
        Some(0i32.into()),
    )?;
    cpu_temp(u32::try_from(&v)?).context("Température processeur ASUS invalide.")
}

// A denied DCOM activation is common under a standard token. Avoid hammering
// both services every three seconds, but recover after a permission change.
// The explicitly authorised worker runs in its own process with a fresh cache.
#[derive(Default)]
struct Retry(Mutex<Option<(Instant, String)>>);

impl Retry {
    fn read(&self, now: Instant, read: impl FnOnce() -> Result<Value>) -> Result<Value> {
        let mut denied = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((retry_at, reason)) = denied.as_ref()
            && now < *retry_at
        {
            bail!("{reason}");
        }
        let result = read();
        *denied = match &result {
            Err(error) if error.is::<AccessDenied>() => {
                Some((now + Duration::from_secs(60), error.to_string()))
            }
            _ => None,
        };
        result
    }
}

pub(super) fn sample_with_retry() -> Result<Value> {
    static RETRY: Retry = Retry(Mutex::new(None));
    RETRY.read(Instant::now(), sample)
}

pub(super) fn sample() -> Result<Value> {
    let _apartment = Apartment::new()?;
    let mut out = json!({});
    let result = read_sensors(&mut out);
    if out["cpu_temp"].is_null() {
        match cpu_fallback() {
            Ok(temp) => out["cpu_temp"] = json!(temp),
            Err(error) => {
                if let Err(primary) = result {
                    // Keep the access-denied type even if only the second
                    // service was blocked. The next attempt must try both.
                    let message = format!("{primary} {error}");
                    let cause = if error.is::<AccessDenied>() {
                        error
                    } else {
                        primary
                    };
                    return Err(cause.context(message));
                }
                let message = format!("Température CPU absente dans AXSP. {error:#}");
                if out == json!({}) {
                    return Err(error.context("Température CPU absente dans AXSP."));
                }
                out["reasons"]["cpu_temp"] = json!(message);
            }
        }
    }
    Ok(out)
}

type Table = [[u32; 2]; 4];

fn scale(table: &Table) -> Result<u32> {
    let max = table[3][1];
    ensure!(
        matches!(max, 100 | 255)
            && table.iter().all(|[x, y]| *x <= 100 && *y <= max)
            && table
                .windows(2)
                .all(|p| p[0][0] <= p[1][0] && p[0][1] <= p[1][1]),
        "Échelle ou courbe ASUS incompatible."
    );
    Ok(max)
}

fn plan(channel: Channel, duty: u8, min: u32, max: u32) -> Result<(u8, Table)> {
    ensure!(
        matches!(max, 100 | 255) && (channel.floor()..=100).contains(&duty) && min <= max,
        "Demande ASUS hors limites."
    );
    let duty = duty.max(60).max((min * 100).div_ceil(max) as u8);
    let y = (u32::from(duty) * max).div_ceil(100);
    Ok((duty, [[20, y], [60, y], [70, max], [100, max]]))
}

// FanControlManager is the only activatable class. CurrentFanCurve may be
// live. Build independent, immutable copies from ordinary integers without
// touching a single ASUS property setter. Vtable order and IIDs come from
// AsusFanControlService 1.0, installed with its x86/x64 universal marshaler.
#[allow(non_snake_case)]
mod snapshot {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{
        DISP_E_BADINDEX, DISP_E_BADPARAMCOUNT, DISP_E_MEMBERNOTFOUND, DISP_E_UNKNOWNNAME,
        E_ACCESSDENIED, E_NOTIMPL, E_POINTER, S_OK,
    };
    use windows_core::{HRESULT, Result as ComResult, implement, interface};

    #[interface("e6bb07b4-f360-45af-814e-eb0d12d55bec")]
    unsafe trait IFanCurve: IDispatch {
        fn NewEnum(&self, out: *mut *mut c_void) -> HRESULT;
        fn Count(&self, out: *mut i32) -> HRESULT;
        fn Item(&self, index: i32, out: *mut *mut c_void) -> HRESULT;
        fn AddPoint(&self, x: i32, y: i32) -> HRESULT;
    }

    #[interface("c3c24163-fc1b-431f-978d-44a9fbac34ec")]
    unsafe trait IFanCurvePoint: IDispatch {
        fn Temperature(&self, out: *mut i32) -> HRESULT;
        fn PutTemperature(&self, value: i32) -> HRESULT;
        fn Speed(&self, out: *mut i32) -> HRESULT;
        fn PutSpeed(&self, value: i32) -> HRESULT;
    }

    #[implement(IFanCurve)]
    struct Data {
        table: Table,
    }

    #[implement(IFanCurvePoint)]
    struct Point {
        pair: [u32; 2],
    }

    impl Data {
        fn point(&self, i: i32) -> ComResult<IFanCurvePoint> {
            let pair = *self.table.get(i as usize).ok_or(DISP_E_BADINDEX)?;
            Ok(Point { pair }.into())
        }
        fn read(&self, id: i32, arg: Option<&VARIANT>) -> ComResult<VARIANT> {
            match (id, arg) {
                (2, None) => Ok((self.table.len() as i32).into()),
                (0, Some(i)) => Ok(self.point(i32::try_from(i)?)?.cast::<IDispatch>()?.into()),
                _ => Err(DISP_E_MEMBERNOTFOUND.into()),
            }
        }
    }

    impl Point {
        fn read(&self, id: i32, arg: Option<&VARIANT>) -> ComResult<VARIANT> {
            match (id, arg) {
                (1 | 2, None) => Ok((self.pair[(id - 1) as usize] as i32).into()),
                _ => Err(DISP_E_MEMBERNOTFOUND.into()),
            }
        }
    }

    // Early-bound and late-bound callers see the same immutable points.
    // No callback takes a lock or calls back into ASUS.
    macro_rules! dispatch {
        ($ty:ident, $names:expr) => {
            impl IDispatch_Impl for $ty {
                fn GetTypeInfoCount(&self) -> ComResult<u32> {
                    Ok(0)
                }
                fn GetTypeInfo(&self, _: u32, _: u32) -> ComResult<ITypeInfo> {
                    Err(E_NOTIMPL.into())
                }
                fn GetIDsOfNames(
                    &self,
                    _: *const GUID,
                    names: *const PCWSTR,
                    n: u32,
                    _: u32,
                    out: *mut i32,
                ) -> ComResult<()> {
                    if n != 1 || names.is_null() || out.is_null() {
                        return Err(DISP_E_UNKNOWNNAME.into());
                    }
                    // SAFETY: COM supplies one terminated member name and one DISPID slot.
                    unsafe {
                        if (*names).is_null() {
                            return Err(E_POINTER.into());
                        }
                        let name = (*names).to_string().map_err(|_| DISP_E_UNKNOWNNAME)?;
                        *out = $names
                            .into_iter()
                            .find(|(s, _)| name.eq_ignore_ascii_case(s))
                            .map(|(_, i)| i)
                            .unwrap_or(-1);
                        if *out == -1 {
                            return Err(DISP_E_UNKNOWNNAME.into());
                        }
                    }
                    Ok(())
                }
                fn Invoke(
                    &self,
                    id: i32,
                    _: *const GUID,
                    _: u32,
                    flags: DISPATCH_FLAGS,
                    args: *const DISPPARAMS,
                    out: *mut VARIANT,
                    _: *mut EXCEPINFO,
                    _: *mut u32,
                ) -> ComResult<()> {
                    if flags != DISPATCH_PROPERTYGET {
                        return Err(DISP_E_MEMBERNOTFOUND.into());
                    }
                    if args.is_null() || out.is_null() {
                        return Err(E_POINTER.into());
                    }
                    // SAFETY: COM owns the optional input and the output slot.
                    unsafe {
                        let arg = match (*args).cArgs {
                            0 => None,
                            1 if !(*args).rgvarg.is_null() => Some(&*(*args).rgvarg),
                            _ => return Err(DISP_E_BADPARAMCOUNT.into()),
                        };
                        out.write(self.read(id, arg)?);
                    }
                    Ok(())
                }
            }
        };
    }
    dispatch!(Data_Impl, [("Count", 2), ("Item", 0)]);
    dispatch!(Point_Impl, [("Temperature", 1), ("Speed", 2)]);

    impl IFanCurve_Impl for Data_Impl {
        unsafe fn NewEnum(&self, _: *mut *mut c_void) -> HRESULT {
            E_NOTIMPL
        }
        unsafe fn Count(&self, out: *mut i32) -> HRESULT {
            if out.is_null() {
                return E_POINTER;
            }
            unsafe {
                *out = self.table.len() as i32;
            }
            S_OK
        }
        unsafe fn Item(&self, i: i32, out: *mut *mut c_void) -> HRESULT {
            if out.is_null() {
                return E_POINTER;
            }
            unsafe {
                *out = std::ptr::null_mut();
            }
            match self.point(i) {
                Ok(point) => {
                    // Transfer one owned IFanCurvePoint reference to the caller.
                    unsafe {
                        *out = point.into_raw();
                    }
                    S_OK
                }
                Err(e) => e.code(),
            }
        }
        unsafe fn AddPoint(&self, _: i32, _: i32) -> HRESULT {
            E_ACCESSDENIED
        }
    }

    impl IFanCurvePoint_Impl for Point_Impl {
        unsafe fn Temperature(&self, out: *mut i32) -> HRESULT {
            if out.is_null() {
                return E_POINTER;
            }
            unsafe {
                *out = self.pair[0] as i32;
            }
            S_OK
        }
        unsafe fn PutTemperature(&self, _: i32) -> HRESULT {
            E_ACCESSDENIED
        }
        unsafe fn Speed(&self, out: *mut i32) -> HRESULT {
            if out.is_null() {
                return E_POINTER;
            }
            unsafe {
                *out = self.pair[1] as i32;
            }
            S_OK
        }
        unsafe fn PutSpeed(&self, _: i32) -> HRESULT {
            E_ACCESSDENIED
        }
    }

    pub(super) fn build(table: Table) -> Result<IDispatch> {
        let curve: IFanCurve = Data { table }.into();
        let dispatch: IDispatch = curve.cast()?;
        // Check the typed interface used by FanControlService as well as the
        // automation representation checked in Curve::copy. All objects here
        // are our own. No vendor object participates in this round trip.
        let typed = dispatch.cast::<IFanCurve>()?;
        let mut count = 0;
        // SAFETY: all out parameters point to live storage; successful Item
        // calls transfer exactly one owned IFanCurvePoint reference.
        unsafe {
            typed.Count(&mut count).ok()?;
            ensure!(count == 4, "Copie ASUS incomplète.");
            for (i, pair) in table.iter().enumerate() {
                let mut raw = std::ptr::null_mut();
                typed.Item(i as i32, &mut raw).ok()?;
                ensure!(!raw.is_null(), "Point de courbe ASUS absent.");
                let point = IFanCurvePoint::from_raw(raw);
                let (mut t, mut speed) = (0, 0);
                point.Temperature(&mut t).ok()?;
                point.Speed(&mut speed).ok()?;
                ensure!(
                    [t as u32, speed as u32] == *pair,
                    "Point de courbe ASUS invalide."
                );
            }
        }
        Ok(dispatch)
    }
}

struct Curve {
    obj: Object,
    points: Vec<Object>,
}

impl Curve {
    fn read(fan: &Object) -> Result<Self> {
        Self::from_object(fan.object("CurrentFanCurve", None)?)
    }

    fn from_object(obj: Object) -> Result<Self> {
        let points = obj.items(4)?;
        ensure!(points.len() == 4, "Courbe ASUS à quatre points requise.");
        Ok(Self { obj, points })
    }

    fn table(&self) -> Result<Table> {
        let mut table = [[0; 2]; 4];
        for (pair, p) in table.iter_mut().zip(&self.points) {
            *pair = [p.number("Temperature")?, p.number("Speed")?];
        }
        Ok(table)
    }

    fn copy(table: Table) -> Result<Self> {
        let copy = Self::from_object(Object(snapshot::build(table)?))?;
        ensure!(
            copy.table()? == table,
            "Relecture de la copie ASUS impossible."
        );
        Ok(copy)
    }

    fn apply(&self, fan: &Object) -> Result<u32> {
        let value = fan.call(
            "ApplyFanCurveButNotSave",
            DISPATCH_METHOD,
            Some(self.obj.0.clone().into()),
        )?;
        // ASUS declares an unsigned result but does not publish an error
        // enumeration. Keep it for diagnostics. Never infer success from it.
        ensure!(
            !value.is_empty(),
            "Réponse ASUS absente lors de la programmation de la courbe."
        );
        u32::try_from(&value).context("Réponse de programmation ASUS illisible.")
    }
}

fn calculated(fan: &Object, temperature: u8) -> Result<u32> {
    let value = fan.call(
        "CalculatedDuty",
        DISPATCH_PROPERTYGET,
        Some(temperature.into()),
    )?;
    ensure!(!value.is_empty(), "Consigne calculée par ASUS absente.");
    u32::try_from(&value).context("Consigne calculée par ASUS illisible.")
}

fn percent(raw: u32, max: u32) -> Result<u8> {
    ensure!(
        matches!(max, 100 | 255) && raw <= max,
        "Échelle de commande ASUS inconnue."
    );
    Ok(((raw * 100 + max / 2) / max) as u8)
}

fn confirmed_duty(fan: &Object, table: &Table) -> Result<u8> {
    let max = scale(table)?;
    // Verify the ordinate scale and two actual interpolator outputs. The
    // service may expose the requested table before the controller accepts it.
    let top = calculated(fan, table[3][0] as u8)?;
    ensure!(
        top == max,
        "Échelle de consigne ASUS incohérente. Maximum lu {top}, attendu {max}."
    );
    for [t, expected] in [table[1], table[2]] {
        let read = calculated(fan, t as u8)?;
        ensure!(
            read.abs_diff(expected) <= 1,
            "ASUS calcule une consigne différente à {t} °C ({read} au lieu de {expected} sur {max})."
        );
    }
    percent(fan.number("DutyCycle")?, max)
}

#[derive(Default)]
struct Reaction {
    since: Option<Instant>,
}

impl Reaction {
    // A fan may be ramping, or the controller may be enforcing its own
    // thermal ramp above 60 °C. Only flag discrepancies that persist. This
    // is a check on the signal, never proof that a motor is spinning.
    fn observe(&mut self, now: Instant, target: u8, signal: u8, cpu: Option<f64>) -> Result<()> {
        let too_low = signal.saturating_add(2) < target;
        let too_high =
            signal > target.saturating_add(2) && cpu.is_some_and(|t| (10.0..=58.0).contains(&t));
        if !too_low && !too_high {
            self.since = None;
            return Ok(());
        }
        let since = self.since.get_or_insert(now);
        ensure!(
            now.saturating_duration_since(*since) < Duration::from_secs(8),
            "ASUS relit la courbe mais la sortie reste à {signal} % pour une demande de {target} %. Vérifie le mode du ventilateur dans Fan Xpert."
        );
        Ok(())
    }
}

fn check_mode(fan: &Object) -> Result<()> {
    ensure!(
        !bool::try_from(&fan.get("IsRpmMode")?)?,
        "Cette prise ASUS est en mode tr/min."
    );
    ensure!(
        fan.number("FanSourceIndex")? == 0,
        "La sonde CPU ASUS n’est pas sélectionnée sur cette prise."
    );
    Ok(())
}

pub(super) struct Asus {
    manager: Object,
    channel: Channel,
    original: Curve,
    baseline: Table,
    last: Table,
    attempted: Option<Table>,
    reaction: Reaction,
    minimum: u8,
    reported_duty: u8,
    // Release every COM object before balancing CoInitializeEx.
    _apartment: Apartment,
}

impl Asus {
    pub(super) fn open(channel: Channel) -> Result<Self> {
        let _apartment = Apartment::new()?;
        let manager = Object::open(FAN)?;
        Self::capture(&manager, channel)
    }

    fn capture(manager: &Object, channel: Channel) -> Result<Self> {
        let apartment = Apartment::new()?;
        let fan = control(manager, channel)?;
        check_mode(&fan)?;
        fan.member("ApplyFanCurveButNotSave")?;
        let baseline = Curve::read(&fan)?.table()?;
        let original = Curve::copy(baseline)?;
        let max = scale(&baseline)?;
        let minimum = plan(channel, channel.floor(), fan.number("MinimalDuty")?, max)?.0;
        let reported_duty = confirmed_duty(&fan, &baseline)?;
        ensure!(
            Curve::read(&fan)?.table()? == baseline,
            "La courbe ASUS a changé pendant la lecture."
        );
        Ok(Self {
            manager: Object(manager.0.clone()),
            channel,
            original,
            baseline,
            last: baseline,
            attempted: None,
            reaction: Reaction::default(),
            minimum,
            reported_duty,
            _apartment: apartment,
        })
    }

    fn verify(&self) -> Result<(Object, Table)> {
        // Obtain the channel again instead of trusting the setter proxy.
        let fan = control(&self.manager, self.channel)?;
        check_mode(&fan)?;
        ensure!(
            self.original.table()? == self.baseline,
            "La copie de secours ASUS n’est plus intacte."
        );
        let table = Curve::read(&fan)?.table()?;
        Ok((fan, table))
    }

    fn transfer(
        &self,
        fan: &Object,
        copy: &Curve,
        expected: &Table,
        previous: &Table,
    ) -> Result<u8> {
        let code = copy.apply(fan)?;
        // Acknowledge only a separately read, exact curve. If the driver
        // still reports the previous one, allow a short, bounded transition.
        for attempt in 0..=2 {
            let (fresh, table) = self
                .verify()
                .with_context(|| format!("Relecture ASUS impossible après le retour {code}."))?;
            if &table == expected {
                match confirmed_duty(&fresh, expected) {
                    Ok(duty) => return Ok(duty),
                    Err(e) if attempt == 2 => bail!("Retour ASUS {code}. {e:#}"),
                    Err(_) => {}
                }
            } else {
                ensure!(
                    &table == previous,
                    "Courbe ASUS modifiée pendant le transfert (retour {code})."
                );
                ensure!(
                    attempt != 2,
                    "ASUS a conservé la courbe précédente (retour {code})."
                );
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        bail!("Courbe ASUS non confirmée (retour {code}).")
    }

    pub(super) fn set(&mut self, duty: u8) -> Result<u8> {
        let (fan, current) = self.verify()?;
        ensure!(
            self.attempted.is_none() && current == self.last,
            "Courbe ASUS modifiée par un autre gestionnaire."
        );
        let (actual, next) = plan(
            self.channel,
            duty,
            fan.number("MinimalDuty")?,
            scale(&self.baseline)?,
        )?;
        self.reported_duty = if next != self.last {
            let stage = Curve::copy(next)?;
            // An RPC error can arrive after the service accepted the curve.
            self.attempted = Some(next);
            let signal = self.transfer(&fan, &stage, &next, &self.last)?;
            self.last = next;
            self.attempted = None;
            signal
        } else {
            confirmed_duty(&fan, &next)?
        };
        let cpu = if self.reported_duty > actual.saturating_add(2) {
            cpu_reading(&self.manager).ok()
        } else {
            None
        };
        self.reaction
            .observe(Instant::now(), actual, self.reported_duty, cpu)?;
        Ok(actual)
    }

    pub(super) fn restore(&mut self) -> Result<()> {
        if self.last == self.baseline && self.attempted.is_none() {
            return Ok(());
        }
        let (fan, current) = self.verify()?;
        if current != self.baseline {
            ensure!(
                current == self.last || self.attempted == Some(current),
                "La courbe ASUS a changé ailleurs. Vérifie le contrôle dans Fan Xpert."
            );
            self.transfer(&fan, &self.original, &self.baseline, &current)
                .context("Restauration ASUS non confirmée. Vérifie Fan Xpert.")?;
        }
        self.last = self.baseline;
        self.attempted = None;
        Ok(())
    }
}

impl Drop for Asus {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

pub(super) fn probe() -> Result<Value> {
    let _apartment = Apartment::new()?;
    let manager = Object::open(FAN)?;
    let mut channels = Vec::new();
    let mut reasons = json!({});
    let mut minimum = json!({});
    let mut reported = json!({});
    for channel in PORTS {
        let id = serde_json::to_value(channel)?;
        let id = id.as_str().context("Nom de prise manquant.")?;
        match Asus::capture(&manager, channel) {
            Ok(device) => {
                channels.push(channel);
                minimum[id] = json!(device.minimum);
                reported[id] = json!(device.reported_duty);
            }
            Err(error) => {
                reasons[id] = json!(format!("{error:#}"));
            }
        }
    }
    let message = if channels.len() == PORTS.len() {
        "ASUS disponible. Courbe temporaire, minimum 60 %, 100 % à 70 °C.".to_owned()
    } else {
        format!("{} prise(s) ASUS disponible(s) sur 5.", channels.len())
    };
    Ok(
        json!({"channels":channels, "message":message, "reasons":reasons, "minimum":minimum, "reported_duty":reported}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_denial_expires_and_never_caches_a_measurement() {
        let retry = Retry::default();
        let start = Instant::now();
        let denied = || Err(AccessDenied("asComSvc").into());
        assert!(retry.read(start, denied).is_err());
        let held = retry.read(start + Duration::from_secs(59), || {
            panic!("DCOM retried too soon")
        });
        assert!(held.unwrap_err().to_string().contains("0x80070005"));
        let next = start + Duration::from_secs(60);
        for temp in [42, 44] {
            let v = retry.read(next, || Ok(json!({"cpu_temp":temp}))).unwrap();
            assert_eq!(v["cpu_temp"], temp);
        }
        assert!(retry.read(next, || bail!("Service en transition")).is_err());
        assert!(retry.read(next, || Ok(json!({"cpu_temp":50}))).is_ok());
    }

    #[test]
    fn measured_signal_respects_calibrated_scale() {
        assert_eq!(percent(153, 255).unwrap(), 60);
        assert_eq!(percent(60, 100).unwrap(), 60);
        assert_eq!(percent(255, 255).unwrap(), 100);
        assert!(percent(101, 100).is_err());
        assert!(percent(255, 0).is_err());
    }

    #[test]
    fn unresponsive_controller_is_detected_without_rejecting_ramps() {
        let mut r = Reaction::default();
        let t = Instant::now();
        r.observe(t, 95, 60, None).unwrap();
        r.observe(t + Duration::from_secs(3), 95, 75, None).unwrap();
        r.observe(t + Duration::from_secs(6), 95, 94, None).unwrap();
        r.observe(t + Duration::from_secs(10), 60, 100, Some(68.))
            .unwrap();
        r.observe(t + Duration::from_secs(20), 60, 100, Some(65.))
            .unwrap();
        r.observe(t + Duration::from_secs(23), 60, 100, Some(47.))
            .unwrap();
        assert!(
            r.observe(t + Duration::from_secs(32), 60, 100, Some(47.))
                .is_err()
        );
        let mut stuck = Reaction::default();
        stuck.observe(t, 100, 65, None).unwrap();
        assert!(
            stuck
                .observe(t + Duration::from_secs(9), 100, 65, None)
                .is_err()
        );
    }

    #[test]
    fn immutable_com_tables_round_trip_without_vendor_objects() {
        let _apt = Apartment::new().unwrap();
        let baseline = [[30, 153], [70, 255], [70, 255], [100, 255]];
        let original = Curve::copy(baseline).unwrap();
        let next = plan(Channel::Cha1, 85, 0, 255).unwrap().1;
        let copy = Curve::copy(next).unwrap();
        assert_eq!(copy.table().unwrap(), next);
        assert_eq!(original.table().unwrap(), baseline);
        assert!(copy.obj.object("Item", Some(-1)).is_err());
        assert!(copy.obj.object("Item", Some(4)).is_err());
    }

    #[test]
    fn physical_names_and_indices_must_match() {
        assert!(matches_control(2, 2, "Chassis Fan 2"));
        assert!(matches_control(2, 3, "CHA_FAN2"));
        assert!(!matches_control(1, 2, "CHA_FAN2"));
        assert!(!matches_control(0, 0, "CPU OPT Fan"));
        assert!(!matches_control(4, 8, "AIO_PUMP"));
        assert!(!matches_control(5, 5, "Chassis Fan 3"));
    }

    #[test]
    fn temperatures_and_speed_are_separate() {
        let mut s = json!({});
        record(&mut s, 0x06040001, "CPU Fan", 1500);
        record(&mut s, 1, "CPU OPT Fan", 0);
        record(&mut s, 4, "Chassis Fan 3 Speed", 860);
        record(&mut s, 5, "AIO Pump", 65535);
        record(&mut s, 7, "CPU Core Voltage", 104);
        record(&mut s, 0x06020001, "CPU", 1200);
        record(&mut s, 2, "Motherboard", 51);
        record(&mut s, 0, "CPU", 255);
        assert_eq!(s, json!({"cpu_rpm":1500, "cpu_opt_rpm":0, "cha3_rpm":860}));
        record(&mut s, 0x06030002, "CPU Package", 725);
        record(&mut s, 0, "CPU Temperature", 60);
        assert_eq!(s["cpu_temp"], 72.5);
    }

    #[test]
    fn every_curve_keeps_the_thermal_ramp() {
        for max in [100, 255] {
            for d in 40..=100 {
                let (duty, curve) = plan(Channel::Cha2, d, 0, max).unwrap();
                assert_eq!(duty, d.max(60));
                assert_eq!(scale(&curve).unwrap(), max);
                assert_eq!(curve[2], [70, max]);
                assert!(curve[0][1] * 100 >= 60 * max);
            }
        }
        assert!(plan(Channel::Aio, 99, 0, 255).is_err());
        assert!(plan(Channel::Cha1, 101, 0, 255).is_err());
        assert!(scale(&[[20, 50], [40, 60], [70, 80], [100, 90]]).is_err());
        assert_eq!(plan(Channel::Cpu, 40, 204, 255).unwrap().0, 80);
    }
}
