//! One-shot, opt-in ambient readings. No microphone, audio samples, files or handles kept.
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::ptr::null_mut;
use windows::Win32::{
    Media::Audio::{
        Endpoints::IAudioMeterInformation, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
        eRender,
    },
    System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    },
};
use windows_sys::Win32::Graphics::Gdi::*;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // Paired with a successful CoInitializeEx on the same worker.
        unsafe { CoUninitialize() }
    }
}

fn output_peak() -> Result<f32> {
    // The meter only exposes an instantaneous normalized peak for eRender.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .context("Échec de l’initialisation audio Windows.")?;
        let _apartment = Apartment;
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .context("Services audio Windows indisponibles.")?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .context("Aucune sortie multimédia Windows par défaut.")?;
        let meter: IAudioMeterInformation = device
            .Activate(CLSCTX_ALL, None)
            .context("La sortie audio ne fournit pas de niveau de crête.")?;
        let value = meter
            .GetPeakValue()
            .context("Lecture du niveau sonore impossible.")?;
        ensure!((0.0..=1.0).contains(&value), "Niveau sonore invalide.");
        Ok(value)
    }
}

struct EdgeBuffer {
    screen: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

impl Drop for EdgeBuffer {
    fn drop(&mut self) {
        // Restore the original selection before freeing our own bitmap.
        unsafe {
            if !self.previous.is_null() {
                SelectObject(self.memory, self.previous);
            }
            if !self.bitmap.is_null() {
                DeleteObject(self.bitmap);
            }
            if !self.memory.is_null() {
                DeleteDC(self.memory);
            }
            if !self.screen.is_null() {
                ReleaseDC(null_mut(), self.screen);
            }
        }
    }
}

const SIDE: i32 = 32;

fn average(colors: impl Iterator<Item = u32>) -> Result<String> {
    let mut total = [0u32; 3];
    let mut count = 0;
    for color in colors {
        ensure!(
            color != u32::MAX,
            "Le bureau ne fournit pas les couleurs demandées."
        );
        for (sum, byte) in total.iter_mut().zip(color.to_le_bytes()) {
            *sum += u32::from(byte);
        }
        count += 1;
    }
    ensure!(count > 0, "Aucune couleur disponible.");
    let [red, green, blue] = total.map(|n| (n + count / 2) / count);
    Ok(format!("#{red:02x}{green:02x}{blue:02x}"))
}

fn edge_color() -> Result<String> {
    // Sample one scan line near each edge, and only the four corresponding rows
    // or columns in a tiny in-memory bitmap. Never copy a complete desktop frame.
    unsafe {
        let mut b = EdgeBuffer {
            screen: GetDC(null_mut()),
            memory: null_mut(),
            bitmap: null_mut(),
            previous: null_mut(),
        };
        ensure!(
            !b.screen.is_null(),
            "Le bureau Windows n’est pas accessible."
        );
        let w = GetDeviceCaps(b.screen, HORZRES as i32);
        let h = GetDeviceCaps(b.screen, VERTRES as i32);
        ensure!(
            w >= SIDE && h >= SIDE,
            "Dimensions de l’écran principal indisponibles."
        );
        b.memory = CreateCompatibleDC(b.screen);
        ensure!(!b.memory.is_null(), "Contexte de couleur indisponible.");
        b.bitmap = CreateCompatibleBitmap(b.screen, SIDE, SIDE);
        ensure!(!b.bitmap.is_null(), "Mémoire graphique indisponible.");
        b.previous = SelectObject(b.memory, b.bitmap);
        ensure!(
            !b.previous.is_null(),
            "Échantillonnage graphique indisponible."
        );
        ensure!(
            SetStretchBltMode(b.memory, COLORONCOLOR) != 0,
            "Réduction de l’image impossible."
        );
        let offset_x = w / 40;
        let offset_y = h / 40;
        for (dx, dy, dw, dh, sx, sy, sw, sh) in [
            (0, 0, SIDE, 1, 0, offset_y, w, 1),
            (0, SIDE - 1, SIDE, 1, 0, h - 1 - offset_y, w, 1),
            (0, 1, 1, SIDE - 2, offset_x, 0, 1, h),
            (SIDE - 1, 1, 1, SIDE - 2, w - 1 - offset_x, 0, 1, h),
        ] {
            ensure!(
                StretchBlt(b.memory, dx, dy, dw, dh, b.screen, sx, sy, sw, sh, SRCCOPY) != 0,
                "Les bords du bureau ne sont pas accessibles."
            );
        }
        let rows = (0..SIDE).flat_map(|x| [(x, 0), (x, SIDE - 1)]);
        let cols = (1..SIDE - 1).flat_map(|y| [(0, y), (SIDE - 1, y)]);
        average(rows.chain(cols).map(|(x, y)| GetPixel(b.memory, x, y)))
    }
}

pub fn run(req: &Value) -> Result<Value> {
    ensure!(
        req["confirm"] == true,
        "Active explicitement l’effet ambiant avant cette lecture."
    );
    match req["action"].as_str() {
        Some("ambient.audio") => Ok(json!({"level":output_peak()?})),
        Some("ambient.screen") => Ok(json!({"color":edge_color()?})),
        _ => bail!("Source ambiante inconnue."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_source_is_read_without_opt_in() {
        for action in ["ambient.audio", "ambient.screen"] {
            for flag in [Value::Null, json!(false), json!("true"), json!(1)] {
                assert!(run(&json!({"action":action,"confirm":flag})).is_err());
            }
        }
        assert!(run(&json!({"action":"ambient.other","confirm":true})).is_err());
    }
    #[test]
    fn colorref_channels_are_converted_to_rgb() {
        assert_eq!(average([0xff00a9].into_iter()).unwrap(), "#a900ff");
        assert_eq!(
            average([0x0000ff, 0xff0000].into_iter()).unwrap(),
            "#800080"
        );
        assert!(average([u32::MAX].into_iter()).is_err());
        assert!(average([].into_iter()).is_err());
    }
}
