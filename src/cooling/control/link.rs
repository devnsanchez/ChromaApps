//! Session-scoped transport. No named endpoint, network listener or command
//! interpreter. Only the thermal worker requests elevation, on explicit
//! confirmation. Opening it never applies a profile.
use super::{Engine, Request, target};
use crate::{
    cooling::{Channel, read_profile},
    lease,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::{
        io::{AsRawHandle, OwnedHandle},
        process::CommandExt,
    },
    process::{Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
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

// Neither the engine nor the desktop JSON dispatcher can construct a launch.
// The worker gets the parent identity from the authenticated pipe, never here.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
enum Message {
    Thermal(Request),
    Launch { cam: bool, events: [usize; 5] },
}

#[derive(Serialize, Deserialize)]
enum Reply<T> {
    Ready { elevated: bool },
    Thermal(Value),
    Launched(Result<T, String>),
}

type Launch = fn(&OwnedHandle, bool, [usize; 5]) -> Result<usize>;

// Adopt the duplicated process handle in the private reader thread. If the
// caller timed out, dropping the queued reply still closes its local handle.
struct ChildHandle(OwnedHandle);
impl<'de> Deserialize<'de> for ChildHandle {
    fn deserialize<D: serde::Deserializer<'de>>(data: D) -> Result<Self, D::Error> {
        let id = usize::deserialize(data)?;
        let raw = id as windows_sys::Win32::Foundation::HANDLE;
        // SAFETY: the kernel validates the handle before returning a PID.
        if (id as isize) <= 0 || unsafe { GetProcessId(raw) } == 0 {
            return Err(serde::de::Error::custom("Processus de session invalide."));
        }
        lease::owned(raw)
            .map(Self)
            .map_err(serde::de::Error::custom)
    }
}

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
fn serve(
    args: &[String],
    launch: Option<Launch>,
    mut handle: impl FnMut(Request) -> Value,
) -> Result<()> {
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
    let rx = reader::<Message>(input);
    // SAFETY: this queries the effective token of the worker itself.
    let elevated = unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } != 0;
    let launch = launch.filter(|_| elevated);
    send(&mut output, &Reply::<usize>::Ready { elevated })?;
    while let Ok(command) = rx.recv_timeout(TIMEOUT) {
        let stop = matches!(command, Message::Thermal(Request::Stop));
        if unsafe { WaitForSingleObject(parent.as_raw_handle(), 0) } != WAIT_TIMEOUT {
            break;
        }
        let result = match command {
            Message::Thermal(req) => Reply::Thermal(handle(req)),
            Message::Launch { cam, events } => Reply::Launched(
                launch
                    .context("Session élevée requise.")
                    .and_then(|start| start(&parent, cam, events))
                    .map_err(|e| format!("{e:#}")),
            ),
        };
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
    let launch = Some(lease::launch_for_session as Launch);
    let result = serve(&args.collect::<Vec<_>>(), launch, |r| engine.handle(r));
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
    let result = serve(&args.collect::<Vec<_>>(), None, |r| {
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
    send(&mut link.input, &Message::Thermal(Request::Check))?;
    match link
        .replies
        .recv_timeout(Duration::from_secs(30))
        .context("Le diagnostic thermique ne répond plus.")?
    {
        Reply::Thermal(result) => Ok(result),
        _ => bail!("Réponse de diagnostic inattendue."),
    }
}

struct Link {
    _child: OwnedHandle,
    input: io::PipeWriter,
    replies: mpsc::Receiver<Reply<ChildHandle>>,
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
        let replies = reader::<Reply<ChildHandle>>(out);
        let ready = replies
            .recv_timeout(TIMEOUT)
            .context("Le processus de surveillance thermique ne répond pas.")?;
        let Reply::Ready { elevated: granted } = ready else {
            bail!("Processus de surveillance non reconnu.");
        };
        ensure!(
            !elevated || granted,
            "Accès Windows non accordé au moteur Chroma."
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
    fn transact(&mut self, req: Message) -> Result<Reply<ChildHandle>> {
        send(&mut self.input, &req)?;
        self.replies
            .recv_timeout(TIMEOUT)
            .context("Le suivi thermique ne répond plus.")
    }
    fn exchange(&mut self, req: Request) -> Result<Value> {
        let Reply::Thermal(mut v) = self.transact(Message::Thermal(req))? else {
            bail!("Réponse thermique inattendue.");
        };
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
// Access detection also runs while RGB locks are held. Never take the
// thermal lock for a status query or allow a stale hint to start a worker.
static SESSION_ELEVATED: AtomicBool = AtomicBool::new(false);

pub(crate) fn session_elevated() -> bool {
    SESSION_ELEVATED.load(Ordering::Acquire)
}

pub(crate) fn launch_lease(cam: bool, events: [usize; 5]) -> Result<OwnedHandle> {
    // A thermal tick may need the Kraken lock already held by this caller.
    // Only the child creation crosses this pipe. The existing event handshake
    // and all service waits happen after we release HUB.
    HUB.try_lock()
        .map_err(|_| anyhow::anyhow!("Lecture thermique en cours. Réessaie dans un instant."))?
        .launch_lease(cam, events)
}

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
    fn disconnected(&mut self, e: anyhow::Error) -> anyhow::Error {
        self.link = None;
        SESSION_ELEVATED.store(false, Ordering::Release);
        let warning = format!("{e:#} Connexion fermée. Vérifie la reprise de la ventilation.");
        self.last = json!({"connected":false,"active":[],"warnings":[warning]});
        anyhow::anyhow!("{warning}")
    }

    fn launch_lease(&mut self, cam: bool, events: [usize; 5]) -> Result<OwnedHandle> {
        let link = self
            .link
            .as_mut()
            .filter(|link| link.elevated)
            .context("Session élevée requise.")?;
        // A failed launch is not a thermal failure. Keep the last sample,
        // channel ownership and warnings exactly as the engine supplied them.
        match link.transact(Message::Launch { cam, events }) {
            Ok(Reply::Launched(Ok(child))) => Ok(child.0),
            Ok(Reply::Launched(Err(reason))) => bail!("{reason}"),
            Ok(_) => Err(self.disconnected(anyhow::anyhow!("Réponse de session inattendue."))),
            Err(e) => Err(self.disconnected(e)),
        }
    }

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
                SESSION_ELEVATED.store(
                    self.link.as_ref().is_some_and(|link| link.elevated),
                    Ordering::Release,
                );
                self.last = info.clone();
                if let Some(message) = info["error"].as_str() {
                    bail!("{message}");
                }
                Ok(info)
            }
            Err(e) => Err(self.disconnected(e)),
        }
    }
}
pub(in crate::cooling) fn command(req: &Value) -> Result<Value> {
    let request = parse(req)?;
    let mut hub = HUB
        .lock()
        .map_err(|_| anyhow::anyhow!("Suivi thermique indisponible."))?;
    if matches!(request, Request::Check) {
        if let Some(link) = &hub.link {
            ensure!(
                !hub.controlling(),
                "Rends les canaux actifs avant de changer de droits."
            );
            // A second confirmation may arrive before the first elevated
            // sample reaches the graph. Reuse the idle worker in that case.
            if link.elevated {
                return hub.exchange(Request::Check);
            }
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
    fn lease_messages_cannot_supply_a_path_pid_or_thermal_handle() {
        let valid = json!({"Launch":{"cam":false,"events":[4,8,12,16,20]}});
        assert!(serde_json::from_value::<Message>(valid.clone()).is_ok());
        for field in ["pid", "exe", "service", "args"] {
            let mut invalid = valid.clone();
            invalid["Launch"][field] = json!("anything");
            assert!(serde_json::from_value::<Message>(invalid).is_err());
        }
        assert!(parse(&json!({"action":"cooling.launch","confirm":true})).is_err());
        assert!(parse(&json!({"action":"cooling.connect","confirm":true,"events":[]})).is_err());
        let nested = json!({"Launched":{"Ok":1234}});
        let msg = json!({"Thermal":nested});
        assert!(matches!(
            serde_json::from_value::<Reply<ChildHandle>>(msg),
            Ok(Reply::Thermal(v)) if v == nested
        ));
        assert!(
            serde_json::from_value::<Reply<ChildHandle>>(json!({"Launched":{"Ok":0}})).is_err()
        );
    }

    #[test]
    fn launch_requires_both_elevated_link_and_worker_permission() {
        let mut hub = Hub::default();
        let events = [4, 8, 12, 16, 20];
        assert!(hub.launch_lease(false, events).is_err());
        let before = json!({"active":[{"channel":"gpu"}],"warnings":["test"]});
        hub.last = before.clone();
        hub.link = Some(fake_link());
        assert!(hub.launch_lease(false, events).is_err());
        hub.link.as_mut().unwrap().elevated = true;
        // The fake worker has no launch function, like the diagnostic worker.
        for cam in [true, false] {
            assert!(hub.launch_lease(cam, events).is_err());
            assert_eq!(hub.last, before);
            assert!(hub.controlling());
        }
        let mut link = hub.link.take().unwrap();
        assert_eq!(link.exchange(Request::Tick).unwrap()["simulated"], true);
        assert_eq!(link.exchange(Request::Stop).unwrap()["released"], true);
    }

    #[test]
    fn lease_result_can_only_observe_the_simulated_worker() {
        let mut link = fake_link();
        let parent =
            lease::owned(unsafe { OpenProcess(PROCESS_DUP_HANDLE, 0, std::process::id()) })
                .unwrap();
        let id = lease::share_lease_status(&parent, &link._child).unwrap();
        let packet = serde_json::to_value(Reply::Launched(Ok(id))).unwrap();
        let Reply::Launched(Ok(child)) =
            serde_json::from_value::<Reply<ChildHandle>>(packet).unwrap()
        else {
            panic!("Réponse de lancement attendue.");
        };
        assert_eq!(unsafe { GetProcessId(child.0.as_raw_handle()) }, unsafe {
            GetProcessId(link._child.as_raw_handle())
        });
        assert_eq!(link.exchange(Request::Stop).unwrap()["released"], true);
        assert_eq!(
            unsafe { WaitForSingleObject(child.0.as_raw_handle(), 3000) },
            0
        );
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
        serve(&args, None, |req| match req {
            Request::Tick => json!({"simulated":true}),
            Request::Stop => json!({"released":true}),
            _ => panic!("Aucune action réelle autorisée en test."),
        })
        .unwrap();
    }
    fn fake_link() -> Link {
        Link::start(false, |exe, args| {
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
        .unwrap()
    }
    #[test]
    fn private_worker_exits_on_release_or_broken_pipe() {
        for graceful in [true, false] {
            let mut link = fake_link();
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
