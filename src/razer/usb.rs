//! Windows metadata handles and feature reports only. No input or output reports.
use super::{Packet, Zone, response};
use anyhow::{Context, Result, bail, ensure};
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Devices::{
        DeviceAndDriverInstallation::{
            CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW,
            CM_Get_Device_Interface_ListW, CR_BUFFER_SMALL, CR_SUCCESS,
        },
        HumanInterfaceDevice::{
            HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData,
            HidD_GetAttributes, HidD_GetFeature, HidD_GetHidGuid, HidD_GetPreparsedData,
            HidD_SetFeature, HidP_GetCaps,
        },
    },
    Foundation::INVALID_HANDLE_VALUE,
    Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
};

pub(super) fn interfaces() -> Result<Vec<u16>> {
    let mut guid = Default::default();
    // SAFETY: CM reports the size of the MULTI_SZ in UTF-16 code units.
    unsafe { HidD_GetHidGuid(&mut guid) };
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    for _ in 0..3 {
        let mut size = 0;
        let status = unsafe { CM_Get_Device_Interface_List_SizeW(&mut size, &guid, null(), flags) };
        ensure!(
            status == CR_SUCCESS && (1..=4_194_304).contains(&size),
            "Inventaire HID indisponible."
        );
        let mut paths = vec![0; size as usize];
        match unsafe {
            CM_Get_Device_Interface_ListW(&guid, null(), paths.as_mut_ptr(), size, flags)
        } {
            CR_BUFFER_SMALL => continue,
            CR_SUCCESS => return Ok(paths),
            _ => bail!("Énumération HID interrompue."),
        }
    }
    bail!("Périphériques USB en cours de connexion.")
}

fn product(path: &[u16]) -> Option<u16> {
    // Only the ASCII vendor prefix and four PID digits are relevant. Leave
    // the (potentially long) instance-specific UTF-16 suffix untouched.
    const PREFIX: &[u8] = br"\\?\hid#vid_1532&pid_";
    let (head, rest) = path.split_first_chunk::<{ PREFIX.len() + 4 }>()?;
    if let Some(&next) = rest.first()
        && next != u16::from(b'&')
        && next != u16::from(b'#')
    {
        return None;
    }
    let ascii = head.map(|unit| u8::try_from(unit).unwrap_or(0));
    let (prefix, pid) = ascii.split_at(PREFIX.len());
    if !prefix.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    u16::from_str_radix(std::str::from_utf8(pid).ok()?, 16).ok()
}

// Preserve interface multiplicity to detect composite arrivals and duplicates.
// Never expose a device path, instance number or serial to the WebView.
pub(super) fn products(paths: &[u16]) -> Vec<u16> {
    let mut ids: Vec<_> = paths.split(|&v| v == 0).filter_map(product).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn passive_products_ignore_order_and_other_vendors_but_keep_multiplicity() {
    let list = [
        r"\\?\hid#vid_1532&pid_02a6&mi_01#private",
        r"\\?\hid#vid_1532&pid_007e#unit",
        r"\\?\hid#vid_1532&pid_02a6&mi_02#private",
        r"\\?\hid#vid_0b05&pid_007d#other",
    ];
    let collect = |paths: &[&str]| products(&paths.join("\0").encode_utf16().collect::<Vec<_>>());
    assert_eq!(collect(&list), vec![0x007e, 0x02a6, 0x02a6]);
    assert_eq!(collect(&list), collect(&[list[2], list[1], list[0]]));
    assert_eq!(collect(&list[2..]), vec![0x02a6]);
    assert!(products(&[0, 0]).is_empty());
}

fn open(path: &[u16], pid: u16) -> Option<OwnedHandle> {
    if path.last() != Some(&0) {
        return None;
    }
    // SAFETY: the path is NUL terminated. Use zero desired access and a
    // shareable handle. Release the preparsed data before leaving this scope.
    unsafe {
        let raw = CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if raw == INVALID_HANDLE_VALUE {
            return None;
        }
        let handle = OwnedHandle::from_raw_handle(raw);
        let mut attrs = HIDD_ATTRIBUTES {
            Size: size_of::<HIDD_ATTRIBUTES>() as u32,
            ..Default::default()
        };
        let mut data = 0;
        if !HidD_GetAttributes(raw, &mut attrs)
            || (attrs.VendorID, attrs.ProductID) != (0x1532, pid)
            || !HidD_GetPreparsedData(raw, &mut data)
        {
            return None;
        }
        let mut caps = HIDP_CAPS::default();
        let status = HidP_GetCaps(data, &mut caps);
        HidD_FreePreparsedData(data);
        (status == HIDP_STATUS_SUCCESS
            && caps.FeatureReportByteLength as usize == size_of::<Packet>())
        .then_some(handle)
    }
}

pub(super) struct Endpoint<'a> {
    pub path: &'a [u16],
    pub pid: u16,
    handle: OwnedHandle,
    wait: Duration,
}

impl<'a> Endpoint<'a> {
    pub fn find(zone: Zone, paths: &'a [u16]) -> Result<Self> {
        // A connected DeathAdder cable takes priority over its idle receiver.
        let (pids, ms): (&[u16], _) = match zone {
            Zone::Mouse => (&[0x007c, 0x007d], 60),
            Zone::Keyboard => (&[0x02a6], 5),
            Zone::Dock => (&[0x007e], 35),
        };
        let candidates: Vec<_> = paths
            .split_inclusive(|&v| v == 0)
            .filter_map(|path| Some((product(path)?, path)))
            .collect();
        let &pid = pids
            .iter()
            .find(|pid| candidates.iter().any(|(id, _)| id == *pid))
            .context("Appareil Razer déconnecté.")?;
        let mut matches = candidates
            .into_iter()
            .filter(|(id, _)| *id == pid)
            .filter_map(|(_, path)| {
                Some(Self {
                    path,
                    pid,
                    handle: open(path, pid)?,
                    wait: Duration::from_millis(ms),
                })
            });
        let endpoint = matches
            .next()
            .context("Canal HID Razer de 91 octets inaccessible.")?;
        ensure!(
            matches.next().is_none(),
            "Plusieurs interfaces Razer identiques. Aucun envoi."
        );
        Ok(endpoint)
    }

    pub fn exchange(&self, request: &Packet) -> Result<Vec<u8>> {
        let handle = self.handle.as_raw_handle();
        let size = size_of::<Packet>() as u32;
        // SAFETY: synchronous calls, exact-size buffers, borrowed handle.
        // Even a read starts with a selector. A busy reply only repeats GET.
        if !unsafe { HidD_SetFeature(handle, request.as_ptr().cast(), size) } {
            return Err(io::Error::last_os_error()).context("Envoi HID Razer impossible.");
        }
        for _ in 0..3 {
            std::thread::sleep(self.wait);
            let mut answer: Packet = [0; 91];
            if !unsafe { HidD_GetFeature(handle, answer.as_mut_ptr().cast(), size) } {
                return Err(io::Error::last_os_error()).context("Lecture HID Razer impossible.");
            }
            if let Some(data) = response(request, &answer)? {
                return Ok(data.to_vec());
            }
        }
        bail!("Appareil Razer occupé.")
    }
}

#[test]
fn only_physical_razer_hid_paths() {
    let pid = |s: &str| product(&s.encode_utf16().collect::<Vec<_>>());
    assert_eq!(pid(r"\\?\HID#VID_1532&PID_02A6&MI_02#x"), Some(0x02a6));
    assert_eq!(pid(r"\\?\hid#vid_1532&pid_007e#x"), Some(0x007e));
    assert_eq!(pid(r"\\?\Hid#Vid_1532&Pid_aBcD"), Some(0xabcd));
    assert_eq!(pid(r"\\?\hid#vid_1532&pid_007#x"), None);
    // UTF-16 code units whose low bytes match 'e' and '#' must not be truncated.
    assert_eq!(pid("\\\\?\\hid#vid_1532&pid_007\u{165}#x"), None);
    assert_eq!(pid("\\\\?\\hid#vid_1532&pid_007e\u{123}x"), None);
    assert_eq!(pid(r"\\?\hid#vid_1532&pid_007e0#x"), None);
    assert_eq!(pid(r"\\?\hid#vid_0b05&pid_007d#x"), None);
    assert_eq!(pid(r"\\?\virtual#vid_1532&pid_007d#x"), None);
}
