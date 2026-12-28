//! Le relais CAMService peut rester en marche. Seul un accès exclusif et
//! ponctuel au Kraken est accepté, sans suspension de service ni suivi USB.
use super::{Report, Target};
use crate::telemetry::{CamService, service_identity};
use anyhow::{Context, Result, ensure};
use hidapi::DeviceInfo;
use std::{fs::OpenOptions, io::Write, os::windows::fs::OpenOptionsExt};

/// Le diagnostic est passif. Une transition du service ou un état
/// inaccessible bloque l'envoi. La disponibilité USB se vérifie à l'écriture.
pub(super) fn ready() -> bool {
    service_identity().is_ok()
}

/// L'appelant détient le verrou KrakenX2 depuis l'inventaire, vérifie
/// l'unicité de la collection HID et écarte les gestionnaires concurrents.
pub(super) fn send(info: &DeviceInfo, report: &Report) -> Result<()> {
    ensure!(
        Target::Kraken.accepts(
            info.vendor_id(),
            info.product_id(),
            info.interface_number(),
            info.usage_page(),
            info.usage(),
        ),
        "Interface d’éclairage du Kraken non reconnue."
    );
    let path = info
        .path()
        .to_str()
        .context("Chemin HID Kraken invalide.")?;
    let before = service_identity()?;
    // Ne jamais ouvrir via hidapi en parallèle : le partage doit être refusé
    // aux autres lecteurs et rédacteurs jusqu'à la fin de ce rapport unique.
    let mut device = OpenOptions::new()
        .write(true)
        .share_mode(0)
        .open(path)
        .context("Kraken occupé ou déconnecté. Vérifie que NZXT CAM est fermé.")?;
    write_rgb(&mut device, report, before, service_identity()?)
}

fn write_rgb(
    device: &mut impl Write,
    report: &Report,
    before: CamService,
    current: CamService,
) -> Result<()> {
    ensure!(
        before == current,
        "État de CAMService modifié pendant l’accès au Kraken."
    );
    ensure!(
        matches!(&report[..5], [2, 0x4c, 0..=2, 0, 2]),
        "Seul le rapport d’éclairage fixe du Kraken est autorisé."
    );
    // Un rapport HID constitue une unité. Ne jamais renvoyer le suffixe
    // d'une écriture partielle comme nouvelle commande.
    let n = device
        .write(report)
        .context("Échec de l’envoi au Kraken.")?;
    ensure!(n == report.len(), "Envoi HID Kraken incomplet.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use CamService::*;

    #[test]
    fn rgb_only_with_a_stable_service() {
        let report = super::super::kraken_report(Some([1, 2, 3]), None, None).unwrap();
        for state in [Absent, Stopped, Running(34)] {
            let mut out = Vec::new();
            write_rgb(&mut out, &report, state, state).unwrap();
            assert_eq!(out, report);
        }
        let mut out = Vec::new();
        for later in [Absent, Stopped, Running(35)] {
            assert!(write_rgb(&mut out, &report, Running(34), later).is_err());
        }
        let mut bad = report;
        bad[1] = 0;
        assert!(write_rgb(&mut out, &bad, Stopped, Stopped).is_err());
        assert!(out.is_empty());
        let mut short = [0; 8];
        assert!(write_rgb(&mut &mut short[..], &report, Stopped, Stopped).is_err());
    }
}
