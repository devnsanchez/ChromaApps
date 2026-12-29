//! Local ACPI provider only. The caller verifies the exact board and chip,
//! maps the approved channels and owns the curve snapshot and rollback.
use anyhow::{Context, Result, ensure};
use std::ptr::null_mut;
use windows::{
    Win32::System::{
        Com::*,
        Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE},
        Variant::{VARIANT, VT_BOOL, VT_BSTR, VT_NULL, VT_UI1},
        Wmi::*,
    },
    core::{BSTR, HRESULT, Interface, PCWSTR, w},
};

const ASUSHW: &str = "466747a0-70ec-11de-8a39-0800200c9a66";
const DISCOVERY_MS: i32 = 1_000;
const REQUEST_MS: i32 = 300;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: created only after successful CoInitializeEx, including S_FALSE.
        unsafe { CoUninitialize() };
    }
}

fn diagnostic(error: anyhow::Error) -> anyhow::Error {
    if let Some(e) = error.downcast_ref::<windows::core::Error>() {
        let code = e.code().0 as u32;
        if matches!(code, 0x80070005 | 0x80041003) {
            return error.context(format!(
                "Accès WMI ASUS refusé (0x{code:08X}). Autorise le moteur de refroidissement dans Windows."
            ));
        }
        return error.context(format!("Interface ACPI ASUS indisponible (0x{code:08X})."));
    }
    error
}

fn complete(call: Option<IWbemCallResult>, timeout: i32) -> Result<IWbemClassObject> {
    let call = call.context("Réponse WMI manquante.")?;
    let mut status = -1;
    // SAFETY: call owns the interface and status remains live throughout.
    // Keep the original HRESULT. The generated GetCallStatus projects the
    // positive WBEM_S_TIMEDOUT into Ok with an undefined operation status.
    let hr = unsafe { (call.vtable().GetCallStatus)(call.as_raw(), timeout, &mut status) };
    hr.ok()?;
    ensure!(hr.0 == 0, "Délai de réponse WMI ASUS dépassé.");
    HRESULT(status).ok()?;
    ensure!(status == 0, "Opération WMI ASUS non confirmée.");
    // SAFETY: the operation has completed. No second blocking wait.
    Ok(unsafe { call.GetResultObject(0)? })
}

fn property(
    object: &IWbemClassObject,
    name: PCWSTR,
    expected: CIMTYPE_ENUMERATION,
) -> Result<VARIANT> {
    let mut value = VARIANT::default();
    let mut ty = 0;
    // SAFETY: all names are static NUL-terminated literals.
    unsafe { object.Get(name, 0, &mut value, Some(&mut ty), None)? };
    ensure!(ty == expected.0, "Type de donnée WMI ASUS inattendu.");
    Ok(value)
}

fn qualifier(set: IWbemQualifierSet, name: PCWSTR) -> Result<VARIANT> {
    let mut value = VARIANT::default();
    // SAFETY: the optional qualifier origin is not requested.
    unsafe { set.Get(name, 0, &mut value, null_mut())? };
    ensure!(!value.is_empty(), "Qualificateur WMI ASUS absent.");
    Ok(value)
}

fn string(value: VARIANT) -> Result<String> {
    ensure!(value.vt() == VT_BSTR, "Texte WMI ASUS absent.");
    Ok(BSTR::try_from(&value)?.to_string())
}

fn flag(object: &IWbemClassObject, name: PCWSTR) -> Result<bool> {
    let value = property(object, name, CIM_BOOLEAN)?;
    ensure!(value.vt() == VT_BOOL, "Indicateur WMI ASUS absent.");
    Ok(bool::try_from(&value)?)
}

fn check_result(result: Result<VARIANT>, writing: bool) -> Result<()> {
    // Some ACPI providers expose only the output byte for a read. Never
    // interpret a negative response, an invalid type or a failed call as
    // successful, and always require explicit approval for curve changes.
    let value = match result {
        Err(e)
            if !writing
                && e.downcast_ref::<windows::core::Error>()
                    .is_some_and(|e| e.code().0 == WBEM_E_NOT_FOUND.0) =>
        {
            return Ok(());
        }
        Ok(v) if !writing && (v.is_empty() || v.vt() == VT_NULL) => return Ok(()),
        other => other?,
    };
    ensure!(
        value.vt() == VT_BOOL && bool::try_from(&value)?,
        "Le micrologiciel ASUS a refusé la demande."
    );
    Ok(())
}

fn local_path(name: &str, path: &str) -> bool {
    // Pass only the provider's exact, relative single-key instance path.
    // A server or namespace prefix can never override the local connection.
    name.len() <= 256
        && name
            .get(..5)
            .is_some_and(|s| s.eq_ignore_ascii_case("ACPI\\"))
        && name.len() > 5
        && name.bytes().all(|b| b.is_ascii_graphic() && b != b'"')
        && path.eq_ignore_ascii_case(&format!(
            "ASUSHW.InstanceName=\"{}\"",
            name.replace('\\', "\\\\")
        ))
}

fn instance(service: &IWbemServices) -> Result<BSTR> {
    // SAFETY: fixed query without interpolation, bounded semisynchronous enumeration.
    let rows = unsafe {
        service.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from("SELECT * FROM ASUSHW WHERE Active = TRUE"),
            WBEM_FLAG_RETURN_IMMEDIATELY | WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_ENSURE_LOCATABLE,
            None,
        )?
    };
    let mut results = [None, None];
    let mut count = 0;
    let hr = unsafe { rows.Next(DISCOVERY_MS, &mut results, &mut count) };
    hr.ok()?;
    ensure!(
        hr.0 != WBEM_S_TIMEDOUT.0,
        "Délai de détection ACPI dépassé."
    );
    ensure!(
        hr.0 == WBEM_S_FALSE.0 && count == 1,
        "Instance ACPI ASUS absente ou ambiguë."
    );
    let row = results[0].as_ref().context("Instance WMI ASUS absente.")?;
    let name = string(property(row, w!("InstanceName"), CIM_STRING)?)?;
    let path = string(property(row, w!("__RELPATH"), CIM_STRING)?)?;
    ensure!(
        flag(row, w!("Active"))? && local_path(&name, &path),
        "Instance WMI ASUS inattendue."
    );
    Ok(BSTR::from(path.as_str()))
}

struct Method {
    name: BSTR,
    input: IWbemClassObject,
    selector: PCWSTR,
}

impl Method {
    fn load(
        class: &IWbemClassObject,
        name: &str,
        id: u32,
        selector: PCWSTR,
        writing: bool,
    ) -> Result<Self> {
        let name = BSTR::from(name);
        let key = PCWSTR(name.as_ptr());
        let mut input = None;
        let mut output = None;
        // SAFETY: the BSTR remains live for both lookups. The signature
        // objects returned by WMI are independently reference-counted.
        unsafe {
            let set = class.GetMethodQualifierSet(key)?;
            ensure!(
                u32::try_from(&qualifier(set, w!("WmiMethodId"))?)? == id,
                "Méthode ACPI ASUS inattendue."
            );
            class.GetMethod(key, 0, &mut input, &mut output)?;
        }
        let input = input.context("Paramètres d’entrée WMI absents.")?;
        let output = output.context("Paramètres de sortie WMI absents.")?;
        let data = if writing { &input } else { &output };
        for (i, (signature, field)) in [
            (&input, selector),
            (&input, w!("Index")),
            (data, w!("Data")),
        ]
        .into_iter()
        .enumerate()
        {
            property(signature, field, CIM_UINT8)?;
            let ids = unsafe { signature.GetPropertyQualifierSet(field)? };
            ensure!(
                u32::try_from(&qualifier(ids, w!("ID"))?)? == i as u32,
                "Ordre des paramètres ACPI ASUS incompatible."
            );
        }
        if writing {
            property(&output, w!("ReturnValue"), CIM_BOOLEAN)?;
        }
        Ok(Self {
            name,
            input,
            selector,
        })
    }
}

pub(super) struct Reader {
    service: IWbemServices,
    path: BSTR,
    sio: Method,
    hwm: Method,
    curve: Result<Method>,
    // Dropped after all COM objects, on the same thread.
    _apartment: Apartment,
}

impl Reader {
    pub(super) fn open() -> Result<Self> {
        Self::connect().map_err(diagnostic)
    }

    fn connect() -> Result<Self> {
        // SAFETY: initialize this thread, without changing process-wide COM
        // security used by the desktop and other independent hardware APIs.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        let apartment = Apartment;
        let locator: IWbemLocator =
            unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)? };
        let empty = BSTR::new();
        let mut pending = None;
        // SAFETY: only local root\WMI, current token, no alternate credentials.
        let service = unsafe {
            let service = locator.ConnectServer(
                &BSTR::from(r"ROOT\WMI"),
                &empty,
                &empty,
                &empty,
                WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
                &empty,
                None,
            )?;
            CoSetProxyBlanket(
                &service,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_PKT_PRIVACY,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            service.GetObject(
                &BSTR::from("ASUSHW"),
                WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
                None,
                Some(&mut pending),
            )?;
            service
        };
        let class = complete(pending, DISCOVERY_MS)?;
        let guid = string(qualifier(unsafe { class.GetQualifierSet()? }, w!("guid"))?)?;
        ensure!(
            guid.eq_ignore_ascii_case(ASUSHW)
                || guid.eq_ignore_ascii_case(&format!("{{{ASUSHW}}}")),
            "Identité ACPI ASUSHW non reconnue."
        );
        let path = instance(&service)?;
        Ok(Self {
            service,
            path,
            sio: Method::load(&class, "asio_hw_fun19", 0x5253494f, w!("LDN"), false)?,
            hwm: Method::load(&class, "asio_hw_fun21", 0x5248574d, w!("Bank"), false)?,
            curve: Method::load(&class, "asio_hw_fun22", 0x5748574d, w!("Bank"), true),
            _apartment: apartment,
        })
    }

    fn invoke(
        &self,
        method: &Method,
        selector: u8,
        index: u8,
        data: Option<u8>,
    ) -> Result<IWbemClassObject> {
        let mut pending = None;
        // SAFETY: these Put calls only populate a fresh local argument
        // object. The sole provider operation is the checked ExecMethod.
        unsafe {
            let input = method.input.SpawnInstance(0)?;
            input.Put(method.selector, 0, &VARIANT::from(selector), 0)?;
            input.Put(w!("Index"), 0, &VARIANT::from(index), 0)?;
            if let Some(data) = data {
                input.Put(w!("Data"), 0, &VARIANT::from(data), 0)?;
            }
            self.service.ExecMethod(
                &self.path,
                &method.name,
                WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
                &input,
                None,
                Some(&mut pending),
            )?;
        }
        let reply = complete(pending, REQUEST_MS)?;
        check_result(
            property(&reply, w!("ReturnValue"), CIM_BOOLEAN),
            data.is_some(),
        )?;
        Ok(reply)
    }

    fn read(&self, method: &Method, selector: u8, index: u8) -> Result<u8> {
        let reply = self.invoke(method, selector, index, None)?;
        let data = property(&reply, w!("Data"), CIM_UINT8)?;
        ensure!(data.vt() == VT_UI1, "Octet ACPI ASUS absent.");
        Ok(u8::try_from(u32::try_from(&data)?)?)
    }

    pub(super) fn sio(&self, ldn: u8, index: u8) -> Result<u8> {
        self.read(&self.sio, ldn, index).map_err(diagnostic)
    }

    pub(super) fn hwm(&self, bank: u8, index: u8) -> Result<u8> {
        self.read(&self.hwm, bank, index).map_err(diagnostic)
    }

    pub(super) fn curve_supported(&self) -> Result<()> {
        self.curve
            .as_ref()
            .map(|_| ())
            .map_err(|e| anyhow::anyhow!("Commande ACPI indisponible. {e:#}"))
    }

    pub(super) fn set_curve_byte(&self, bank: u8, index: u8, data: u8) -> Result<()> {
        ensure!(
            !cfg!(test) && super::writable(bank, index, data),
            "Point de courbe interdit."
        );
        let curve = self
            .curve
            .as_ref()
            .map_err(|e| anyhow::anyhow!("Courbe ACPI indisponible. {e:#}"))?;
        self.invoke(curve, bank, index, Some(data))
            .map_err(diagnostic)?;
        ensure!(
            self.hwm(bank, index)? == data,
            "Point de courbe ACPI non confirmé."
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_changes_require_an_explicit_true_response() {
        for writing in [false, true] {
            assert!(check_result(Ok(VARIANT::from(true)), writing).is_ok());
            assert!(check_result(Ok(VARIANT::from(false)), writing).is_err());
            assert!(check_result(Ok(VARIANT::from(1u8)), writing).is_err());
            assert_eq!(
                check_result(Ok(VARIANT::default()), writing).is_err(),
                writing
            );
        }
    }

    #[test]
    fn accepts_only_the_local_acpi_key_returned_by_wmi() {
        let name = r"ACPI\PNP0C14\0_0";
        let path = r#"ASUSHW.InstanceName="ACPI\\PNP0C14\\0_0""#;
        assert!(local_path(name, path));
        assert!(!local_path(name, &format!(r"\\other\ROOT\WMI:{path}")));
        assert!(!local_path(name, &path.replace("ASUSHW", "ASUSManagement")));
        assert!(!local_path(name, &path.replace("0_0", "0_1")));
        assert!(!local_path(r"USB\X", r#"ASUSHW.InstanceName="USB\\X""#));
    }
}
