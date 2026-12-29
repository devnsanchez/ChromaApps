//! Exclusive Windows transport for the validated Kraken X2 collection.

use super::{CamService, LENGTH, Link, Report, environment, telemetry};
use anyhow::{Result, bail, ensure};
use serde_json::Value;
use std::{
    ffi::OsString,
    fs::{File, OpenOptions},
    os::windows::{
        ffi::OsStringExt,
        fs::OpenOptionsExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Devices::HumanInterfaceDevice::*,
    Foundation::*,
    Storage::FileSystem::{FILE_FLAG_OVERLAPPED, ReadFile, WriteFile},
    System::{
        IO::*,
        Threading::{CreateEventW, ResetEvent, WaitForSingleObject},
    },
};

pub(super) struct Device {
    file: File,
    event: OwnedHandle,
    identity: (Vec<u16>, CamService),
    output_len: usize,
}

impl Device {
    pub(super) fn open(identity: (Vec<u16>, CamService)) -> Result<Self> {
        let path = &identity.0;
        ensure!(
            path.len() > 1 && path.last() == Some(&0),
            "Chemin Kraken invalide."
        );
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OVERLAPPED)
            .open(OsString::from_wide(&path[..path.len() - 1]))
            .map_err(|_| {
                anyhow::anyhow!("Accès exclusif au Kraken refusé. Vérifie que CAM est fermé.")
            })?;
        let handle = file.as_raw_handle();
        // SAFETY: the opened handle lives until after all requests. Caps and
        // attributes are POD outputs. Release the preparsed data on every path.
        unsafe {
            let mut attributes = HIDD_ATTRIBUTES {
                Size: size_of::<HIDD_ATTRIBUTES>() as u32,
                ..Default::default()
            };
            ensure!(
                HidD_GetAttributes(handle, &mut attributes)
                    && (attributes.VendorID, attributes.ProductID) == (0x1e71, 0x170e),
                "Identité USB Kraken X2 non vérifiée."
            );
            let mut data = 0;
            ensure!(
                HidD_GetPreparsedData(handle, &mut data),
                "Descripteur HID Kraken inaccessible."
            );
            let mut caps: HIDP_CAPS = std::mem::zeroed();
            let status = HidP_GetCaps(data, &mut caps);
            HidD_FreePreparsedData(data);
            ensure!(
                status == HIDP_STATUS_SUCCESS
                    && (caps.UsagePage, caps.Usage) == (0xff00, 1)
                    && (15..=LENGTH).contains(&(caps.InputReportByteLength as usize)),
                "Collection ou longueur des rapports Kraken incompatible."
            );
            let event = CreateEventW(null(), 1, 0, null());
            ensure!(!event.is_null(), "Événement Kraken indisponible.");
            Ok(Self {
                file,
                event: OwnedHandle::from_raw_handle(event),
                identity,
                output_len: caps.OutputReportByteLength as usize,
            })
        }
    }

    fn io(&mut self, data: &mut [u8], write: bool) -> Result<usize> {
        let handle = self.file.as_raw_handle();
        let event = self.event.as_raw_handle();
        let mut op = OVERLAPPED {
            hEvent: event,
            ..Default::default()
        };
        let mut count = 0;
        // SAFETY: one request at a time. Neither data nor OVERLAPPED is moved
        // or freed until completion, including after a cancellation request.
        unsafe {
            ensure!(ResetEvent(event) != 0, "Événement Kraken invalide.");
            let completed = if write {
                WriteFile(
                    handle,
                    data.as_ptr(),
                    data.len() as u32,
                    null_mut(),
                    &mut op,
                )
            } else {
                ReadFile(
                    handle,
                    data.as_mut_ptr(),
                    data.len() as u32,
                    null_mut(),
                    &mut op,
                )
            };
            if completed == 0 {
                ensure!(
                    GetLastError() == ERROR_IO_PENDING,
                    "Accès HID Kraken interrompu."
                );
                let timeout = if write { 300 } else { 1100 };
                if WaitForSingleObject(event, timeout) != WAIT_OBJECT_0 {
                    CancelIoEx(handle, &op);
                    GetOverlappedResult(handle, &op, &mut count, 1);
                    bail!("Délai USB du Kraken dépassé.");
                }
            }
            ensure!(
                GetOverlappedResult(handle, &op, &mut count, 1) != 0,
                "Échec de la communication Kraken."
            );
        }
        Ok(count as usize)
    }
}

impl Link for Device {
    fn check(&self) -> Result<()> {
        ensure!(
            self.identity == environment()?,
            "L’identité du Kraken ou l’état de CAMService a changé."
        );
        Ok(())
    }

    fn sample(&mut self) -> Result<Value> {
        // A report queued before the last write would not be a fresh reading.
        // SAFETY: only this handle's input queue is flushed, with no pending IO.
        ensure!(
            unsafe { HidD_FlushQueue(self.file.as_raw_handle()) },
            "Actualisation du relevé Kraken impossible."
        );
        let mut data = [0; LENGTH];
        // As in the passive reader, accept both the short 04 report and the
        // padded one. The decoder verifies the returned length and report ID.
        let received = self.io(&mut data, false)?;
        ensure!(received <= data.len(), "Relevé Kraken trop long.");
        telemetry::decode_kraken(&data[..received])
    }

    fn output_len(&self) -> usize {
        self.output_len
    }

    fn send(&mut self, packet: &Report) -> Result<usize> {
        packet.decode()?;
        let mut bytes = packet.0;
        // Windows expects OutputReportByteLength including report number.
        // transfer() bounds this length and decode() checks all padding is zero.
        self.io(&mut bytes[..self.output_len], true)
    }
}
