//! Query the read-only RustPilot MCP channel once per burst, in addition to
//! the shared Windows device lock. Never start, edit or stop RustSynapse.
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Child, Command, Stdio},
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::Threading::{CREATE_NO_WINDOW, WaitForSingleObject},
};

const UNKNOWN: &str =
    "Activité USB de RustSynapse non vérifiable par RustPilot. Réessaie dans un instant.";
const BUSY: &str =
    "RustSynapse effectue une opération ou pilote les appareils Razer. Réessaie après l’opération.";

const KEEP_ALIVE: Duration = Duration::from_secs(2);
const MAX_REPLY: u64 = 65_536;

struct Pilot {
    child: Child,
    replies: mpsc::Receiver<Vec<u8>>,
    id: u64,
}

fn reply(bytes: &[u8], id: u64) -> Result<Value> {
    let mut response: Value = serde_json::from_slice(bytes).context(UNKNOWN)?;
    ensure!(
        response["jsonrpc"] == "2.0"
            && response["id"] == id
            && response.get("error").is_none()
            && response["result"].is_object(),
        UNKNOWN
    );
    Ok(response["result"].take())
}

fn data(mut result: Value) -> Result<Value> {
    ensure!(
        result["isError"] == false && result["structuredContent"]["data"].is_object(),
        UNKNOWN
    );
    Ok(result["structuredContent"]["data"].take())
}

impl Pilot {
    fn open() -> Result<Self> {
        Self::connect(Command::new(crate::update::pilot()?).arg("mcp"))
    }

    fn connect(command: &mut Command) -> Result<Self> {
        let mut child = command
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .context(UNKNOWN)?;
        let mut out = BufReader::new(child.stdout.take().context(UNKNOWN)?);
        let (send, replies) = mpsc::sync_channel(1);
        let mut pilot = Self {
            child,
            replies,
            id: 0,
        };
        thread::Builder::new()
            .spawn(move || {
                loop {
                    let mut line = Vec::new();
                    if out
                        .by_ref()
                        .take(MAX_REPLY)
                        .read_until(b'\n', &mut line)
                        .is_err()
                        || !line.ends_with(b"\n")
                        || send.send(line).is_err()
                    {
                        break;
                    }
                }
            })
            .context(UNKNOWN)?;
        let info = pilot.request(
            "initialize",
            json!({
                "protocolVersion":"2025-06-18", "capabilities":{},
                "clientInfo":{"name":"RustCoreChroma","version":env!("CARGO_PKG_VERSION")}
            }),
        )?;
        ensure!(
            info["serverInfo"]["name"] == "rustpilot" && info["protocolVersion"] == "2025-06-18",
            UNKNOWN
        );
        pilot.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        Ok(pilot)
    }

    fn send(&mut self, message: Value) -> Result<()> {
        writeln!(self.child.stdin.as_mut().context(UNKNOWN)?, "{message}").context(UNKNOWN)
    }

    fn request(&mut self, method: &str, params: Value) -> Result<Value> {
        self.id += 1;
        self.send(json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}))?;
        let line = self
            .replies
            .recv_timeout(Duration::from_millis(1500))
            .context(UNKNOWN)?;
        reply(&line, self.id)
    }

    fn ask(&mut self, name: &str, arguments: Value) -> Result<Value> {
        data(self.request("tools/call", json!({"name":name,"arguments":arguments}))?)
    }
}

impl Drop for Pilot {
    fn drop(&mut self) {
        // EOF asks only our private MCP helper to exit. Bound cleanup if hung.
        drop(self.child.stdin.take());
        // SAFETY: this is the live handle of the child we created.
        if unsafe { WaitForSingleObject(self.child.as_raw_handle(), 200) } != WAIT_OBJECT_0 {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

#[derive(Default)]
struct Probe {
    connected: bool,
    idle_at: Option<Instant>,
}

impl Probe {
    fn check(
        &mut self,
        fresh: bool,
        mut ask: impl FnMut(&str, Value) -> Result<Value>,
    ) -> Result<()> {
        if !fresh
            && self
                .idle_at
                .is_some_and(|t| t.elapsed() < Duration::from_millis(200))
        {
            return Ok(());
        }
        self.idle_at = None;
        if !self.connected {
            let status = ask("rustpilot_status", json!({"app":"rustsynapse"}))?;
            ensure!(
                status["online"] == true && status["app"] == "rustsynapse",
                UNKNOWN
            );
            let entry = ask(
                "rustpilot_catalog",
                json!({"app":"rustsynapse","action":"state"}),
            )?;
            ensure!(entry["name"] == "state" && entry["write"] == false, UNKNOWN);
        }
        self.connected = false;
        let status = ask("rustsynapse_read", json!({"action":"state"}))?;
        self.connected = true;
        for key in [
            "waiting",
            "dialog",
            "auto",
            "synapse",
            "streaming",
            "indicator",
            "assignments",
            "shortcuts",
            "measuring",
            "analog_active",
        ] {
            ensure!(status[key] == false, BUSY);
        }
        // Newer versions may report macro activity separately.
        for key in ["recording", "macro_active", "playing"] {
            ensure!(status.get(key).is_none_or(|v| *v == false), BUSY);
        }
        self.idle_at = Some(Instant::now());
        Ok(())
    }
}

struct Burst {
    pilot: Pilot,
    probe: Probe,
    opened: Instant,
    last: Instant,
}

struct Channel {
    burst: Option<Burst>,
    failed: Option<Instant>,
}

static ACTIVE: Mutex<Channel> = Mutex::new(Channel {
    burst: None,
    failed: None,
});

fn expire(opened: Instant) {
    let mut wait = KEEP_ALIVE;
    loop {
        thread::sleep(wait);
        let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
        let Some(burst) = active.burst.as_ref().filter(|b| b.opened == opened) else {
            return;
        };
        wait = KEEP_ALIVE.saturating_sub(burst.last.elapsed());
        if wait.is_zero() {
            active.burst = None;
            return;
        }
    }
}

pub(super) fn check(present: bool, fresh: bool) -> Result<()> {
    let mut active = ACTIVE.lock().unwrap_or_else(|e| e.into_inner());
    active.check(present, fresh, Pilot::open)
}

impl Channel {
    fn check(
        &mut self,
        present: bool,
        fresh: bool,
        start: impl FnOnce() -> Result<Pilot>,
    ) -> Result<()> {
        if !present {
            self.burst = None;
            self.failed = None;
            return Ok(());
        }
        if self.burst.is_none() {
            // A missing/offline connector must not trigger one spawn per frame.
            ensure!(
                self.failed.is_none_or(|t| t.elapsed() >= KEEP_ALIVE),
                UNKNOWN
            );
            self.failed = Some(Instant::now());
            let pilot = start()?;
            let opened = Instant::now();
            thread::Builder::new()
                .spawn(move || expire(opened))
                .context(UNKNOWN)?;
            self.burst = Some(Burst {
                pilot,
                probe: Probe::default(),
                opened,
                last: opened,
            });
        }
        let burst = self.burst.as_mut().context(UNKNOWN)?;
        let result = burst
            .probe
            .check(fresh, |name, args| burst.pilot.ask(name, args));
        burst.last = Instant::now();
        // Busy is a complete reply. A missing or malformed reply invalidates the channel.
        if !burst.probe.connected {
            self.burst = None;
            self.failed = Some(Instant::now());
        } else {
            self.failed = None;
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle() -> Value {
        json!({"waiting":false,"dialog":false,"auto":false,"synapse":false,
            "streaming":false,"indicator":false,"assignments":false,"shortcuts":false,
            "measuring":false,"analog_active":false,"dirty":true})
    }

    #[test]
    fn burst_uses_a_single_read_only_mcp_process_and_closes_it_when_peer_leaves() {
        // A private stdio echo fixture. No RustPilot, desktop or HID calls.
        let mut channel = Channel {
            burst: None,
            failed: None,
        };
        let mut launches = 0;
        for fresh in [false, false, true, true] {
            channel
                .check(true, fresh, || {
                    launches += 1;
                    Pilot::connect(Command::new("node").arg("tests/razer-mcp.cjs"))
                })
                .unwrap();
        }
        assert_eq!(launches, 1);
        assert!(channel.burst.as_ref().unwrap().pilot.id >= 6);
        channel.check(false, true, || panic!("no peer")).unwrap();
        assert!(channel.burst.is_none());
    }

    #[test]
    fn offline_channel_stops_repeated_spawns_and_never_grants_access() {
        let mut channel = Channel {
            burst: None,
            failed: None,
        };
        assert!(
            channel
                .check(true, false, || anyhow::bail!("absent"))
                .is_err()
        );
        for fresh in [true, false, true] {
            assert!(
                channel
                    .check(true, fresh, || panic!("duplicate process"))
                    .is_err()
            );
        }
        assert!(channel.check(false, true, || panic!("no peer")).is_ok());
        assert!(channel.failed.is_none());
    }

    #[test]
    fn read_only_status_per_burst_and_fresh_check_on_commit() {
        let mut probe = Probe::default();
        probe
            .check(false, |name, args| {
                Ok(match name {
                    "rustpilot_status" if args == json!({"app":"rustsynapse"}) => {
                        json!({"online":true,"app":"rustsynapse"})
                    }
                    "rustpilot_catalog"
                        if args == json!({"app":"rustsynapse","action":"state"}) =>
                    {
                        json!({"name":"state","write":false})
                    }
                    "rustsynapse_read" if args == json!({"action":"state"}) => idle(),
                    _ => panic!("unexpected command"),
                })
            })
            .unwrap();
        probe.check(false, |_, _| panic!("cached frame")).unwrap();
        let mut busy = idle();
        busy["playing"] = json!(true);
        assert!(
            probe
                .check(true, |name, _| {
                    assert_eq!(name, "rustsynapse_read");
                    Ok(busy.clone())
                })
                .is_err()
        );
        assert!(probe.idle_at.is_none());
    }

    #[test]
    fn mcp_requires_a_correlated_structured_success() {
        let packet = json!({"jsonrpc":"2.0","id":12,"result":{"isError":false,
            "structuredContent":{"data":idle()}}})
        .to_string();
        assert_eq!(data(reply(packet.as_bytes(), 12).unwrap()).unwrap(), idle());
        assert!(reply(packet.as_bytes(), 13).is_err());
        assert!(reply(br#"{"jsonrpc":"2.0","id":12,"error":{},"result":{}}"#, 12).is_err());
        assert!(reply(b"invalid", 12).is_err());
        assert!(data(json!({"isError":true,"structuredContent":{"data":idle()}})).is_err());
        assert!(data(json!({"isError":false,"content":[{"text":"ok"}]})).is_err());
    }

    #[test]
    fn active_automation_or_unknown_state_cannot_grant_usb_access() {
        for key in [
            "waiting",
            "dialog",
            "synapse",
            "streaming",
            "indicator",
            "auto",
            "shortcuts",
            "assignments",
            "analog_active",
            "measuring",
            "recording",
            "macro_active",
        ] {
            let mut probe = Probe {
                connected: true,
                idle_at: None,
            };
            let mut status = idle();
            status[key] = json!(true);
            assert!(
                probe.check(false, |_, _| Ok(status.clone())).is_err(),
                "{key}"
            );
            assert!(probe.check(false, |_, _| Ok(Value::Null)).is_err());
            assert!(probe.check(false, |_, _| anyhow::bail!("offline")).is_err());
            assert!(!probe.connected && probe.idle_at.is_none());
        }
    }
}
