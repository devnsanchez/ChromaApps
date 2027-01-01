//! Maintien du dernier envoi Gen1 pendant la session de l'éditeur.
use super::{BoardBurst, Color, Link, Scene, board_profile_epoch, device_lock, send_board};
use anyhow::{Context, Result};
use hidapi::HidDevice;
use std::{sync::Mutex, thread, time::Duration};

pub(super) const INTERVAL: Duration = Duration::from_millis(65);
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
    fixed: u8,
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
            fixed: burst.fixed,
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
        let mut frame = 0u8;
        while self.epoch == board_profile_epoch() {
            // Même cadence et contrôle des conflits que la série initiale.
            frame = (frame + 1) % 4;
            link.wait_for_board(INTERVAL, frame == 0)?;
            if self.epoch != board_profile_epoch() {
                break;
            }
            let _guard = lock()?;
            if self.epoch != board_profile_epoch() {
                break;
            }
            // La trame complète maintient la synchronisation de la tour sans
            // reprogrammer le mode du ruban entre deux envois.
            send_board(
                link,
                self.color,
                self.fixed,
                Some(self.leds),
                self.pixels.as_deref(),
            )?;
        }
        Ok(())
    }
}
