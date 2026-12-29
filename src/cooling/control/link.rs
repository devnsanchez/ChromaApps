//! Session-scoped transport. No named endpoint, network listener or command
//! interpreter. Only the thermal worker requests elevation, once at normal
//! desktop startup or on explicit retry. Opening it never applies a profile.
use super::{Engine, Request, target};
use crate::{
    cooling::{Channel, read_profile},
    lease,
};
use anyhow::{Context, Result, bail, ensure};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::{
        io::{AsRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Command, Stdio},
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::WAIT_TIMEOUT,
    Storage::FileSystem::{FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_TYPE_PIPE, GetFileType},
    System::Threading::*,
};

const MODE: &str = "--chroma-cooling-session";
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX: u64 = 32_768;

fn reader<T: DeserializeOwned + Send + 'static>(
    input: impl Read + Send + 'static,
) -> mpsc::Receiver<T> {
    let (tx, rx) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let mut lines = BufReader::new(input);
        loop {
            let mut line = Vec::new();
            if lines
                .by_ref()
                .take(MAX)
                .read_until(b'\n', &mut line)
                .is_err()
                || !line.ends_with(b"\n")
            {
                break;
            }
            let Ok(item) = serde_json::from_slice(&line) else {
                break;
            };
            if tx.send(item).is_err() {
                break;
            }
        }
    });
    rx
}
fn send(w: &mut impl Write, v: &impl serde::Serialize) -> Result<()> {
    let mut msg = serde_json::to_vec(v)?;
    ensure!(msg.len() < MAX as usize, "Message thermique trop long.");
    msg.push(b'\n');
    w.write_all(&msg)?;
    Ok(())
}
fn channel(parent: &OwnedHandle, id: usize, access: u32) -> Result<File> {
    let h = lease::duplicate(parent, id, access)?;
    // SAFETY: the duplicated kernel handle is valid for this scope.
    ensure!(
        unsafe { GetFileType(h.as_raw_handle()) } == FILE_TYPE_PIPE,
        "Canal privé requis."
    );
    Ok(File::from(h))
}
fn serve(args: &[String], mut handle: impl FnMut(Request) -> Value) -> Result<()> {
    ensure!(args.len() == 3, "Session invalide.");
    let pid = args[0].parse()?;
    // SAFETY: only minimal process information and duplication rights.
    let parent = lease::owned(unsafe {
        OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_DUP_HANDLE | PROCESS_SYNCHRONIZE,
            0,
            pid,
        )
    })?;
    ensure!(
        lease::image_name(parent.as_raw_handle())?
            == lease::image_name(unsafe { GetCurrentProcess() })?,
        "Application inattendue."
    );
    let input = channel(&parent, args[1].parse()?, FILE_GENERIC_READ)?;
    let mut output = channel(&parent, args[2].parse()?, FILE_GENERIC_WRITE)?;
    let rx = reader::<Request>(input);
    send(&mut output, &json!({"ready":true}))?;
    while let Ok(command) = rx.recv_timeout(TIMEOUT) {
        let stop = matches!(command, Request::Stop);
        if unsafe { WaitForSingleObject(parent.as_raw_handle(), 0) } != WAIT_TIMEOUT {
            break;
        }
        let result = handle(command);
        send(&mut output, &result)?;
        if stop {
            break;
        }
    }
    Ok(())
}
pub fn helper() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(MODE) {
        return None;
    }
    if cfg!(test) {
        return Some(1);
    }
    let mut engine = Engine::default();
    let result = serve(&args.collect::<Vec<_>>(), |r| engine.handle(r));
    Some(if engine.stop_all().is_ok() && result.is_ok() {
        0
    } else {
        1
    })
}

/// Separate CLI entry point. No Engine, active profile, GPU or fan writes.
/// The elevated child accepts one request and can only run the fixed audit.
pub fn diagnostic_helper() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some(MODE) {
        return None;
    }
    let mut used = false;
    let result = serve(&args.collect::<Vec<_>>(), |r| {
        if !cfg!(test) && matches!(r, Request::Check) && !used {
            used = true;
            match super::super::firmware::diagnose() {
                Ok(v) => v,
                Err(e) => json!({"ok":false,"message":format!("{e:#}"),"hardware_write":false}),
            }
        } else {
            json!({"ok":false,"message":"Diagnostic en lecture seule."})
        }
    });
    Some(i32::from(result.is_err()))
}

pub fn diagnose(req: &Value) -> Result<Value> {
    ensure!(
        req == &json!({"action":"cooling.diagnose","confirm":true}),
        "Confirme le diagnostic en lecture seule avec droits Windows."
    );
    ensure!(
        super::super::firmware::supported(),
        "Carte mère non prise en charge."
    );
    let mut link = Link::open(true)?;
    send(&mut link.input, &Request::Check)?;
    link.replies
        .recv_timeout(Duration::from_secs(30))
        .context("Le diagnostic thermique ne répond plus.")
}

struct Link {
    _child: OwnedHandle,
    input: io::PipeWriter,
    replies: mpsc::Receiver<Value>,
    elevated: bool,
    check: Value,
}
impl Link {
    fn open(elevated: bool) -> Result<Self> {
        ensure!(!cfg!(test), "Session désactivée pendant les tests.");
        // SAFETY: this queries the effective token of the calling process.
        let admin = unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } != 0;
        Self::start(elevated || admin, |exe, args| {
            if elevated && !admin {
                lease::Session::elevated(exe, args)
            } else {
                Ok(Command::new(exe)
                    .args(args.split_ascii_whitespace())
                    .creation_flags(CREATE_NO_WINDOW)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()?
                    .into())
            }
        })
    }
    fn start(
        elevated: bool,
        spawn: impl FnOnce(&std::path::Path, &str) -> Result<OwnedHandle>,
    ) -> Result<Self> {
        let (r, input) = io::pipe()?;
        let (out, w) = io::pipe()?;
        let args = format!(
            "{MODE} {} {} {}",
            std::process::id(),
            r.as_raw_handle() as usize,
            w.as_raw_handle() as usize
        );
        let exe = std::env::current_exe()?;
        let child = spawn(&exe, &args)?;
        let replies = reader::<Value>(out);
        let ready = replies
            .recv_timeout(TIMEOUT)
            .context("Le processus de surveillance thermique ne répond pas.")?;
        ensure!(
            ready["ready"] == true,
            "Processus de surveillance non reconnu."
        );
        // The helper now owns its copies. The parent must never retain an
        // extra writer which could mask a disconnect.
        drop((r, w));
        Ok(Self {
            _child: child,
            input,
            replies,
            elevated,
            check: Value::Null,
        })
    }
    fn exchange(&mut self, req: Request) -> Result<Value> {
        send(&mut self.input, &req)?;
        let mut v = self
            .replies
            .recv_timeout(TIMEOUT)
            .context("Le suivi thermique ne répond plus.")?;
        if v["check"].is_object() {
            let mut next = v["check"].take();
            if v["active"]
                .as_array()
                .is_some_and(|a| a.iter().any(|r| r["channel"] == "gpu"))
            {
                next["gpu"] = self.check["gpu"].clone();
            }
            self.check = next;
        }
        // Return the previous capability report, even during manual mode:
        // a new NVIDIA probe would itself reject a non-automatic policy.
        v["check"] = self.check.clone();
        v["connected"] = json!(true);
        v["elevated"] = json!(self.elevated);
        Ok(v)
    }
}
#[derive(Default)]
struct Hub {
    link: Option<Link>,
    last: Value,
}
static HUB: Mutex<Hub> = Mutex::new(Hub {
    link: None,
    last: Value::Null,
});

fn parse(req: &Value) -> Result<Request> {
    ensure!(
        req["confirm"] == true,
        "Confirmation du changement de régulation requise."
    );
    let action = req["action"].as_str().unwrap_or_default();
    let extra = match action {
        "cooling.apply" => "profile",
        "cooling.restore" => "channel",
        _ => "",
    };
    ensure!(
        req.as_object().is_some_and(|o| o
            .keys()
            .all(|k| matches!(k.as_str(), "action" | "n" | "confirm")
                || (!extra.is_empty() && k == extra))),
        "Paramètre de session inattendu."
    );
    Ok(match action {
        "cooling.connect" => Request::Check,
        "cooling.disconnect" => Request::Stop,
        "cooling.apply" => {
            let p = read_profile(&req["profile"])?;
            target(p.channel)?;
            Request::Apply(p)
        }
        "cooling.restore" => {
            let c: Channel = serde_json::from_value(req["channel"].clone())?;
            target(c)?;
            Request::Restore(c)
        }
        _ => bail!("Action de session inconnue."),
    })
}
impl Hub {
    fn controlling(&self) -> bool {
        self.last["active"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
    }

    fn prepare(&mut self, open: impl FnOnce() -> Result<Link>) -> Result<Value> {
        self.link = Some(open().inspect_err(|e| {
            self.last = json!({"connected":false,"active":[],
                "warnings":[format!("Accès avancé indisponible. {e:#}")]});
        })?);
        self.exchange(Request::Check)
    }

    fn exchange(&mut self, req: Request) -> Result<Value> {
        let stop = matches!(&req, Request::Stop);
        let link = self
            .link
            .as_mut()
            .context("Aucune session de refroidissement ouverte.")?;
        match link.exchange(req) {
            Ok(mut info) => {
                if stop {
                    self.link = None;
                    info["connected"] = json!(false);
                    info["elevated"] = json!(false);
                    info["check"] = Value::Null;
                }
                self.last = info.clone();
                if let Some(message) = info["error"].as_str() {
                    bail!("{message}");
                }
                Ok(info)
            }
            Err(e) => {
                self.link = None;
                let warning =
                    format!("{e:#} Connexion fermée. Vérifie la reprise de la ventilation.");
                self.last = json!({"connected":false,"active":[],"warnings":[warning]});
                bail!("{warning}")
            }
        }
    }
}
pub fn startup() {
    if cfg!(test) {
        return;
    }
    let active = crate::Active::new();
    thread::spawn(move || {
        let _active = active;
        let Ok(mut hub) = HUB.lock() else { return };
        if hub.link.is_some() {
            return;
        }
        // A USB-only installation does not need an administrator prompt.
        let asus = super::firmware::supported()
            || match super::asus::probe() {
                Ok(_) => true,
                Err(error) => error.is::<super::asus::AccessDenied>(),
            };
        if asus || super::gpu::probe().is_ok() {
            let _ = hub.prepare(|| Link::open(true));
        }
    });
}
pub(in crate::cooling) fn command(req: &Value) -> Result<Value> {
    let request = parse(req)?;
    let mut hub = HUB
        .lock()
        .map_err(|_| anyhow::anyhow!("Suivi thermique indisponible."))?;
    if matches!(request, Request::Check) {
        if hub.link.is_some() {
            ensure!(
                hub.last["active"].as_array().is_none_or(Vec::is_empty),
                "Rends les canaux actifs avant de changer de droits."
            );
            hub.exchange(Request::Stop)?;
        }
        return hub.prepare(|| Link::open(true));
    } else if matches!(request, Request::Apply(_)) && hub.link.is_none() {
        hub.link = Some(Link::open(false)?);
        hub.exchange(Request::Check)?;
    }
    hub.exchange(request)
}
pub(in crate::cooling) fn monitor(sample: &mut Value) {
    let Ok(mut hub) = HUB.try_lock() else { return };
    if hub.link.is_some() {
        let _ = hub.exchange(Request::Tick);
    }
    if !hub.last.is_object() {
        return;
    }
    let mut status = hub.last.clone();
    let data = status["sample"].take();
    if status["connected"] == true {
        super::super::merge_board(sample, &data);
    }
    sample["cooling_control"] = status;
}
pub fn connected() -> bool {
    HUB.try_lock().ok().is_none_or(|hub| hub.link.is_some())
}
pub fn controlling() -> bool {
    HUB.try_lock().ok().is_none_or(|hub| hub.controlling())
}
pub(in crate::cooling) fn refresh() -> Result<Value> {
    let mut hub = HUB
        .lock()
        .map_err(|_| anyhow::anyhow!("Suivi thermique indisponible."))?;
    if hub.link.is_some() {
        hub.exchange(Request::Check)?;
    }
    let mut status = hub.last.clone();
    drop(hub);
    if status.is_object() {
        let mut check = status["check"].take();
        if !check.is_object() {
            check = super::check();
        }
        check["session"] = status;
        return Ok(check);
    }
    Ok(super::check())
}
pub fn shutdown() -> Result<()> {
    let mut hub = HUB
        .lock()
        .map_err(|_| anyhow::anyhow!("Vérifie la reprise de la ventilation."))?;
    if hub.link.is_some() {
        hub.exchange(Request::Stop)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn denied_startup_never_arms_a_motor_and_idle_access_allows_updates() {
        let mut hub = Hub::default();
        assert!(hub.prepare(|| bail!("Accès refusé")).is_err());
        assert!(hub.link.is_none());
        assert!(hub.last["warnings"][0].as_str().unwrap().contains("refusé"));
        assert!(!hub.controlling());
        hub.last = json!({"connected":true,"elevated":true,"active":[]});
        assert!(!hub.controlling());
        hub.last["active"] = json!([{"channel":"gpu","duty":80}]);
        assert!(hub.controlling());
    }
    #[test]
    fn fake_worker_process() {
        let Ok(line) = std::env::var("CHROMA_TEST_PRIVATE_PIPES") else {
            return;
        };
        let args = line
            .split_ascii_whitespace()
            .skip(1)
            .map(String::from)
            .collect::<Vec<_>>();
        serve(&args, |req| match req {
            Request::Tick => json!({"simulated":true}),
            Request::Stop => json!({"released":true}),
            _ => panic!("Aucune action réelle autorisée en test."),
        })
        .unwrap();
    }
    #[test]
    fn private_worker_exits_on_release_or_broken_pipe() {
        for graceful in [true, false] {
            let mut link = Link::start(false, |exe, args| {
                Ok(Command::new(exe)
                    .args([
                        "--exact",
                        "cooling::control::link::tests::fake_worker_process",
                    ])
                    .env("CHROMA_TEST_PRIVATE_PIPES", args)
                    .creation_flags(CREATE_NO_WINDOW)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .spawn()?
                    .into())
            })
            .unwrap();
            assert_eq!(link.exchange(Request::Tick).unwrap()["simulated"], true);
            if graceful {
                assert_eq!(link.exchange(Request::Stop).unwrap()["released"], true);
            }
            drop(link.input);
            assert_eq!(
                unsafe { WaitForSingleObject(link._child.as_raw_handle(), 3000) },
                0
            );
        }
    }
    #[test]
    fn only_explicit_profile_actions_can_change_ownership() {
        for req in [
            json!({"action":"cooling.connect"}),
            json!({"action":"cooling.disconnect","confirm":false}),
            json!({"action":"cooling.restore","channel":"kraken_fan","confirm":true}),
            json!({"action":"cooling.apply","confirm":true,"sample":{"cpu_temp":30}}),
            json!({"action":"cooling.connect","confirm":true,"path":"anything"}),
        ] {
            assert!(parse(&req).is_err());
        }
        assert!(
            parse(&json!({"action":"cooling.restore","channel":"cha2","confirm":true})).is_ok()
        );
    }
    #[test]
    fn private_pipe_roundtrip_and_eof() {
        let (r, mut w) = io::pipe().unwrap();
        let process =
            lease::owned(unsafe { OpenProcess(PROCESS_DUP_HANDLE, 0, std::process::id()) })
                .unwrap();
        let duplicate_read =
            channel(&process, r.as_raw_handle() as usize, FILE_GENERIC_READ).unwrap();
        let mut duplicate_write =
            channel(&process, w.as_raw_handle() as usize, FILE_GENERIC_WRITE).unwrap();
        let replies = reader::<Request>(duplicate_read);
        send(&mut duplicate_write, &Request::Restore(Channel::Cha2)).unwrap();
        assert!(matches!(
            replies.recv_timeout(Duration::from_secs(2)),
            Ok(Request::Restore(Channel::Cha2))
        ));
        drop((duplicate_write, r));
        w.flush().unwrap();
        drop(w);
        assert!(matches!(
            replies.recv_timeout(Duration::from_secs(2)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
    }
}
