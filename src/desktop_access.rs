//! Desktop permissions are ephemeral. Profile data must never grant access.
//! The WebView is trusted code. This gate protects against accidental or
//! stale commands from another control, not a compromised process.
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU8, Ordering};

const LIGHTS: u8 = 1;
const TOWER: u8 = 2;

#[derive(Default)]
pub struct Permissions(AtomicU8);

impl Permissions {
    pub fn check(&self, msg: &mut Value, smoke: bool) -> Result<Option<Value>> {
        let action = msg["action"].as_str().unwrap_or_default();
        let rights = self.0.load(Ordering::SeqCst);
        match action {
            "access.lights" | "access.tower" => {
                ensure!(!smoke && msg["confirm"] == true, "Accord explicite requis.");
                let next = match (action, msg["enabled"].as_bool()) {
                    ("access.lights", Some(true)) => rights | LIGHTS,
                    ("access.lights", Some(false)) => 0,
                    ("access.tower", Some(true)) if rights & LIGHTS != 0 => rights | TOWER,
                    ("access.tower", Some(false)) => rights & !TOWER,
                    _ => bail!("Active d’abord les envois lumineux."),
                };
                self.0.store(next, Ordering::SeqCst);
                return Ok(Some(
                    json!({"lights":next & LIGHTS != 0, "tower":next & TOWER != 0}),
                ));
            }
            "rgb.live" | "rgb.apply" | "rgb.test" | "aura.start" | "aura.apply" => {
                ensure!(rights & LIGHTS != 0, "Éclairage en aperçu uniquement.");
            }
            "direct.start" | "direct.keep" => {
                ensure!(rights & TOWER != 0, "Suspension ASUS non autorisée.");
            }
            "cooling.apply" | "cooling.kraken_apply" | "cooling.kraken_full" => {
                ensure!(
                    !smoke && msg["confirm"] == true && msg["approvedAction"] == action,
                    "Confirme la commande des moteurs dans Refroidissement."
                );
                if let Some(fields) = msg.as_object_mut() {
                    fields.remove("approvedAction");
                }
            }
            // Restoration and emergency release remain accessible.
            _ => {}
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rights_start_empty_and_lights_never_imply_asus() {
        let p = Permissions::default();
        let run = |action, enabled| {
            p.check(
                &mut json!({"action":action,"enabled":enabled,"confirm":true}),
                false,
            )
        };
        assert!(run("rgb.live", true).is_err());
        assert!(run("access.tower", true).is_err());
        assert!(run("direct.stop", true).is_ok());
        run("access.lights", true).unwrap();
        assert!(run("rgb.live", true).is_ok());
        assert!(run("direct.start", true).is_err());
        run("access.tower", true).unwrap();
        assert!(run("direct.start", true).is_ok());
        run("access.lights", false).unwrap();
        assert!(run("direct.start", true).is_err());
        assert!(run("rgb.live", true).is_err());
        assert!(
            p.check(&mut json!({"action":"access.lights","enabled":true}), false)
                .is_err()
        );
    }
    #[test]
    fn motor_approval_is_specific_and_not_forwarded_to_the_driver() {
        let p = Permissions::default();
        for action in [
            "cooling.apply",
            "cooling.kraken_apply",
            "cooling.kraken_full",
        ] {
            let mut req = json!({"action":action,"confirm":true});
            assert!(p.check(&mut req, false).is_err());
            req["approvedAction"] = json!("cooling.restore");
            assert!(p.check(&mut req, false).is_err());
            req["approvedAction"] = json!(action);
            assert!(p.check(&mut req, true).is_err());
            assert!(p.check(&mut req, false).unwrap().is_none());
            assert!(req.get("approvedAction").is_none());
        }
    }
}
