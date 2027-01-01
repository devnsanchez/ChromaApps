//! Desktop permissions are ephemeral. Profile data must never grant access.
//! The WebView is trusted code. This gate protects against accidental or
//! stale commands from another control, not a compromised process.
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU8, Ordering};

const LIGHTS: u8 = 1;
const TOWER: u8 = 2;
const OPENING: u8 = 4;

#[derive(Default)]
pub struct Permissions {
    rights: AtomicU8,
    manual_session: bool,
}

impl Permissions {
    pub fn new(manual_session: bool) -> Self {
        Self {
            manual_session,
            ..Default::default()
        }
    }

    /// With the reader installed only an explicit request opens a session.
    /// Grant both capabilities together, after the worker has answered.
    pub fn open_session(&self, connect: impl FnOnce() -> Result<Value>) -> Result<Value> {
        self.rights
            .compare_exchange(0, OPENING, Ordering::SeqCst, Ordering::SeqCst)
            .map_err(|_| anyhow::anyhow!("Accès à Chroma déjà demandé."))?;
        let cooling = connect().and_then(|cooling| {
            ensure!(
                cooling["connected"] == true && cooling["elevated"] == true,
                "Windows n’a pas accordé les droits demandés."
            );
            Ok(cooling)
        });
        if self.manual_session && cooling.is_err() {
            self.rights.store(0, Ordering::SeqCst);
        }
        let cooling = cooling?;
        self.rights.store(LIGHTS | TOWER, Ordering::SeqCst);
        Ok(json!({"lights":true, "tower":true, "cooling":cooling}))
    }

    pub fn check(&self, msg: &mut Value, smoke: bool) -> Result<Option<Value>> {
        let action = msg["action"].as_str().unwrap_or_default();
        let rights = self.rights.load(Ordering::SeqCst);
        match action {
            "access.session" => {
                ensure!(
                    !smoke && msg["confirm"] == true && rights == 0,
                    "Ouverture de session refusée."
                );
            }
            "access.tower" => {
                ensure!(!smoke && msg["confirm"] == true, "Accord explicite requis.");
                ensure!(rights & LIGHTS != 0, "Ouvre d’abord la session Chroma.");
                let next = match msg["enabled"].as_bool() {
                    Some(true) => rights | TOWER,
                    Some(false) => rights & !TOWER,
                    None => bail!("État de l’accès ASUS manquant."),
                };
                self.rights.store(next, Ordering::SeqCst);
                if next & TOWER == 0 {
                    chroma::lighting::cancel_board_profile();
                }
                return Ok(Some(
                    json!({"lights":next & LIGHTS != 0, "tower":next & TOWER != 0}),
                ));
            }
            "rgb.live" | "rgb.apply" | "rgb.test" | "aura.start" | "aura.apply" => {
                ensure!(rights & LIGHTS != 0, "Éclairage en aperçu uniquement.");
                if action == "aura.start" || msg["colors"].get("board").is_some() {
                    chroma::lighting::cancel_board_profile();
                }
                if action == "rgb.live" {
                    // Capture before spawning. Only the current desktop session can
                    // arm a refresh, even if a stale IPC message supplies an epoch.
                    let gen1 = msg["boardGen1"] == true && msg["colors"].get("board").is_some();
                    let profile = gen1 && msg["boardProfile"] == true;
                    let refresh =
                        gen1 && rights & TOWER != 0 && (profile || msg["settled"] == true);
                    let epoch = chroma::lighting::board_profile_epoch();
                    msg["boardProfileEpoch"] = json!(profile.then_some(epoch));
                    msg["boardRefreshEpoch"] = json!(refresh.then_some(epoch));
                }
            }
            "direct.start" | "direct.keep" => {
                ensure!(rights & TOWER != 0, "Suspension ASUS non autorisée.");
                chroma::lighting::cancel_board_profile();
            }
            "direct.stop" | "direct.resume" => chroma::lighting::cancel_board_profile(),
            "cooling.connect" | "cam_direct.start" => {
                ensure!(
                    !smoke && rights & LIGHTS != 0,
                    "Choisis « LED et refroidissement » pour autoriser les commandes."
                );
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
    fn refresh_requires_a_completed_gen1_gesture_and_tower_access() {
        let permissions = Permissions::default();
        let live = |extra: Value| {
            let mut msg = json!({"action":"rgb.live", "colors":{"board":"#0600FF"},
                "boardGen1":true, "confirm":true, "boardRefreshEpoch":42});
            msg.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            permissions.check(&mut msg, false).unwrap();
            msg["boardRefreshEpoch"].is_u64()
        };
        permissions
            .open_session(|| Ok(json!({"connected":true,"elevated":true})))
            .unwrap();
        assert!(!live(json!({})));
        assert!(!live(json!({"settled":true, "colors":{"ring":"#0600FF"}})));
        assert!(!live(json!({"boardProfile":true, "boardGen1":false})));
        assert!(live(json!({"boardProfile":true})));
        assert!(live(json!({"settled":true})));
        permissions
            .check(
                &mut json!({"action":"access.tower","enabled":false,"confirm":true}),
                false,
            )
            .unwrap();
        assert!(!live(json!({"boardProfile":true})));
        assert!(!live(json!({"settled":true})));
    }
    #[test]
    fn one_session_grants_lights_and_asus_only_after_the_worker_answers() {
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
        assert!(run("cooling.connect", true).is_err());
        assert!(run("access.session", true).unwrap().is_none());
        let result = p
            .open_session(|| {
                assert!(run("rgb.live", true).is_err());
                assert!(p.open_session(|| panic!("double demande")).is_err());
                Ok(json!({"connected":true,"elevated":true}))
            })
            .unwrap();
        assert_eq!(result["lights"], true);
        assert_eq!(result["tower"], true);
        assert!(run("access.session", true).is_err());
        assert!(run("rgb.live", true).is_ok());
        assert!(run("direct.start", true).is_ok());
        run("access.tower", false).unwrap();
        assert!(run("direct.start", true).is_err());
        run("access.tower", true).unwrap();
        assert!(run("direct.start", true).is_ok());
    }
    #[test]
    fn monitoring_allows_manual_retry_without_granting_rights_on_cancel() {
        let p = Permissions::new(true);
        assert!(p.open_session(|| bail!("Annulé")).is_err());
        assert!(p.check(&mut json!({"action":"rgb.live"}), false).is_err());
        assert!(p.open_session(|| Ok(json!({"connected":false}))).is_err());
        p.open_session(|| {
            assert!(p.open_session(|| panic!("double demande")).is_err());
            Ok(json!({"connected":true,"elevated":true}))
        })
        .unwrap();
        assert!(p.open_session(|| panic!("session active")).is_err());
    }
    #[test]
    fn refusal_and_smoke_tests_never_authorize_or_repeat_the_request() {
        let p = Permissions::default();
        assert!(
            p.check(&mut json!({"action":"access.session","confirm":true}), true)
                .is_err()
        );
        assert!(
            p.check(&mut json!({"action":"access.session"}), false)
                .is_err()
        );
        assert!(
            p.open_session(|| Ok(json!({"connected":true,"elevated":false})))
                .is_err()
        );
        assert!(
            p.open_session(|| panic!("nouvelle demande Windows"))
                .is_err()
        );
        for action in [
            "rgb.live",
            "direct.start",
            "access.tower",
            "cam_direct.start",
            "cooling.connect",
        ] {
            assert!(
                p.check(
                    &mut json!({"action":action,"enabled":true,"confirm":true}),
                    false
                )
                .is_err()
            );
        }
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
