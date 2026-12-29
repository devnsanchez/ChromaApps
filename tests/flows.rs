use chroma::dispatch;
use serde_json::{Value, json};
use std::process::Command;

fn cmd(a: &str, args: Value) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_chroma-cli"))
        .args([a, &args.to_string()])
        .output()
        .unwrap()
}
#[test]
fn cli_contract() {
    let data = cmd("list", json!({}));
    assert!(data.status.success());
    let r: Value = serde_json::from_slice(&data.stdout).unwrap();
    assert_eq!(r["app"], "chroma");
    for a in [
        "rgb.plan",
        "status",
        "cooling.catalog",
        "cooling.diagnose",
        "devices.list",
        "profiles.list",
        "sensors",
    ] {
        assert!(r["actions"].as_array().unwrap().contains(&json!(a)));
    }
    for a in [
        "rgb.apply",
        "rgb.test",
        "display.set",
        "settings.save",
        "aura.start",
        "ambient.audio",
    ] {
        let out = cmd(a, json!({"colors":{"keyboard":"#ffffff"}}));
        assert!(!out.status.success(), "{a}");
    }
}
#[test]
fn firmware_diagnostic_rejects_all_override_arguments_before_elevation() {
    for args in [
        json!({}),
        json!({"confirm":"true"}),
        json!({"confirm":false}),
        json!({"confirm":true,"index":0}),
        json!({"confirm":true,"channel":"cpu"}),
        json!({"confirm":true,"profile":{}}),
    ] {
        let out = cmd("cooling.diagnose", args);
        assert!(!out.status.success());
        assert!(String::from_utf8_lossy(&out.stderr).contains("Confirme le diagnostic"));
    }
}
#[test]
fn preview_and_restore_are_separate() {
    let tmp = tempfile::tempdir().unwrap();
    let scene = json!({"name":"Après-midi","scene":{"colors":{"logo":"#A900FF","keyboard":"#FFFFFF","ring":"#A900FF"}}});
    let base = json!({"version":1,"profiles":[scene],"active":"Après-midi"});
    let req = json!({"action":"settings.save","value":base});
    assert!(dispatch(tmp.path(), &req, false).is_err());
    dispatch(tmp.path(), &req, true).unwrap();
    let copy = dispatch(tmp.path(), &json!({"action":"settings.get"}), false).unwrap();
    assert_eq!(copy, base);
    for invalid in [
        json!({"version":3}),
        json!({"version":1,"cooling":{"selected":"pump"}}),
        json!({"version":1,"profiles":[{"scene":{"colors":{"logo":"#123"}},"name":"Bad"}]}),
    ] {
        assert!(
            dispatch(
                tmp.path(),
                &json!({"action":"settings.save","value":invalid}),
                true
            )
            .is_err()
        );
        assert_eq!(
            dispatch(tmp.path(), &json!({"action":"settings.get"}), false).unwrap(),
            base
        );
    }
}
#[test]
fn invalid_pixels_never_activate_a_device() {
    let tmp = tempfile::tempdir().unwrap();
    for obj in [
        json!({"ring":["#FFFFFF"]}),
        json!({"board":["#FFFFFF"]}),
        json!({"keyboard":["#FFFFFF"]}),
    ] {
        let req = json!({"action":"rgb.plan","colors":{"ring":"#aa88FF","board":"#AA88FF","keyboard":"#AA88FF"},"pixels":obj});
        assert!(dispatch(tmp.path(), &req, false).is_err());
    }
}
#[test]
fn live_only_accepts_valid_editor_requests() {
    let tmp = tempfile::tempdir().unwrap();
    let mut req = json!({"action":"rgb.live","colors":{"keyboard":"#00FFAA"}});
    assert!(dispatch(tmp.path(), &req, true).is_err());
    req["confirm"] = json!(true);
    assert!(dispatch(tmp.path(), &req, false).is_err());
    req["colors"]["keyboard"] = json!("invalid");
    assert!(dispatch(tmp.path(), &req, true).is_err());
}
#[test]
fn no_hardware_action_in_night_model() {
    let tmp = tempfile::tempdir().unwrap();
    let night = json!({"colors":{"logo":"#000000","keyboard":"#000000","ring":"#000000"}});
    let r = json!({"action":"settings.save","value":{"version":1,"scene":night,"profiles":[],"active":"Nuit"}});
    assert!(dispatch(tmp.path(), &r, true).is_ok());
    assert_eq!(chroma::WRITES.load(std::sync::atomic::Ordering::SeqCst), 0);
}
