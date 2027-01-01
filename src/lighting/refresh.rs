//! Maintien du dernier envoi Gen1 pendant la session de l'éditeur.
use super::{BoardBurst, Color, Link, Scene, board_profile_epoch, device_lock, direct, packet};
use anyhow::{Context, Result};
use hidapi::HidDevice;
use std::{sync::Mutex, thread, time::Duration};

const INTERVAL: Duration = Duration::from_secs(1);
static ERROR: Mutex<Option<(u64, String)>> = Mutex::new(None);

pub(crate) fn take_error() -> Option<(u64, String)> {
    ERROR
        .lock()
        .ok()?
        .take()
        .filter(|(id, _)| *id == board_profile_epoch())
}

pub(super) struct Frame {
    epoch: u64,
    mode: u8,
    leds: u8,
    color: Color,
    pixels: Option<Vec<Color>>,
}

impl Frame {
    pub(super) fn prepare(
        scene: &Scene,
        burst: Option<&BoardBurst>,
        repeated: bool,
        settled: bool,
    ) -> Option<Self> {
        let epoch = scene.refresh_epoch?;
        let burst = burst?;
        if !(repeated || settled)
            || epoch != board_profile_epoch()
            || !burst.ar42
            || !burst.gen1
            || !burst.lit
            || burst.onboard
        {
            return None;
        }
        Some(Self {
            epoch,
            mode: burst.strip_mode,
            leds: burst.leds?,
            color: scene.board?,
            pixels: scene.pixels.strip.clone(),
        })
    }

    // Garder uniquement la poignée qui vient de réussir. En cas de retrait
    // USB, ne jamais rouvrir le chemin sur un périphérique de remplacement.
    pub(super) fn start(self, device: HidDevice) -> Result<()> {
        thread::Builder::new()
            .name("chroma-argb".into())
            .spawn(move || {
                let result = self.run(&device, || {
                    let output = device_lock("RGB.Board")?;
                    let board = device_lock("B550Aura")?;
                    Ok((output, board))
                });
                if let Err(error) = result
                    && let Ok(mut slot) = ERROR.lock()
                    && self.epoch == board_profile_epoch()
                {
                    *slot = Some((self.epoch, format!("Maintien du ruban interrompu. {error}")));
                }
            })
            .context("Impossible de démarrer le maintien du ruban.")?;
        Ok(())
    }

    pub(super) fn run<G>(&self, link: &impl Link, lock: impl Fn() -> Result<G>) -> Result<()> {
        while self.epoch == board_profile_epoch() {
            link.wait_for_board(INTERVAL, true)?;
            if self.epoch != board_profile_epoch() {
                break;
            }
            let _guard = lock()?;
            if self.epoch != board_profile_epoch() {
                break;
            }
            // Comme à la fin d'un geste, confirmer le mode direct du seul
            // ruban. Ne jamais refaire SetGen1 ni écrire en mémoire permanente.
            link.send(&packet([0xec, 0x35, self.mode, 0, 0, 0xff]))?;
            direct(link, 0, self.leds, self.color, self.pixels.as_deref())?;
        }
        Ok(())
    }
}
