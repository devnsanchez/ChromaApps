#![windows_subsystem = "windows"]
mod close_request;
mod desktop_access;
mod embedded;
use anyhow::Result;
use serde_json::{Value, json};
use std::{sync::Arc, thread, time::Duration};
use tao::{
    dpi::{LogicalSize, Size},
    event::{Event, WindowEvent},
    event_loop::{ControlFlow, EventLoopBuilder},
    window::{Icon, WindowBuilder},
};
use tray_icon::{
    MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use wry::{WebContext, WebViewBuilder};

const HTML: &str = include_str!(concat!(env!("OUT_DIR"), "/index.html"));

#[test]
fn embedded_ui_matches_sources() {
    let expected = include_str!("../ui/index.html")
        .replace("/*STYLE*/", include_str!("../ui/style.css"))
        .replace("/*COOLSTYLE*/", include_str!("../ui/cooling.css"))
        .replace("<!--LOGO-->", include_str!("../assets/brand.svg"))
        .replace("/*ICONS*/", include_str!("../ui/icons.js"))
        .replace("/*RIG*/", include_str!("../ui/rig.js"))
        .replace("/*COOL*/", include_str!("../ui/cooling.js"))
        .replace("/*MONITOR*/", include_str!("../ui/monitor.js"))
        .replace("/*APP*/", include_str!("../ui/app.js"));
    let (before, after) = expected.split_once("script-src 'unsafe-inline'").unwrap();
    let actual = HTML
        .strip_prefix(before)
        .and_then(|html| html.strip_suffix(after))
        .expect("L’interface intégrée diffère des sources");
    assert!(actual.starts_with("script-src 'sha256-"));
}

#[test]
fn embedded_ui_only_allows_the_six_bundled_scripts() {
    use base64::prelude::{BASE64_STANDARD, Engine as _};
    use sha2::{Digest, Sha256};

    let (_, policy) = HTML.split_once("script-src ").unwrap();
    let mut hashes = policy.split_once(';').unwrap().0.split_ascii_whitespace();
    assert_eq!(HTML.matches("<script>").count(), 6);
    for block in HTML.split("<script>").skip(1) {
        let script = block.split_once("</script>").unwrap().0;
        let hash = hashes
            .next()
            .unwrap()
            .strip_prefix("'sha256-")
            .unwrap()
            .strip_suffix('\'')
            .unwrap();
        let normalized = script.replace("\r\n", "\n").replace('\r', "\n");
        assert_eq!(
            BASE64_STANDARD.decode(hash).unwrap(),
            Sha256::digest(normalized).as_slice()
        );
    }
    assert!(hashes.next().is_none());
    for rule in ["form-action", "frame-src", "connect-src", "script-src-attr"] {
        assert!(HTML.contains(&format!("{rule} 'none'")));
    }
}

// Value's Display writes JSON directly, without rebuilding a tree for the envelope.
fn ipc_reply(id: u64, result: Result<Value, String>) -> String {
    match result {
        Ok(v) => format!("window.receive(...[{id},null,{v}])"),
        Err(message) => format!("window.receive(...[{id},{}])", Value::String(message)),
    }
}

#[test]
fn ipc_reply_preserves_json_and_escapes_errors() {
    let value = json!({"profiles":[{"name":"Écran \"1\"\n\\", "active":true}, null]});
    let expected = json!([42, null, value]);
    assert_eq!(
        ipc_reply(42, Ok(value)),
        format!("window.receive(...{expected})")
    );
    let error = "\"] );\r\nÉchec \\";
    let expected = json!([9, error]);
    assert_eq!(
        ipc_reply(9, Err(error.into())),
        format!("window.receive(...{expected})")
    );
}

enum Msg {
    Js(String),
    FrameTheme { light: bool },
    Menu(String),
    Measure(Value),
    Smoke(String),
}

// DWM expects COLORREF (BGR). Follow the main and mini-monitor CSS.
fn frame_colors(light: bool) -> [u32; 3] {
    if light {
        [0xf8f5f2, 0x2c2218, 0xe0dad3]
    } else {
        [0x191411, 0xf8f5f2, 0x403730]
    }
}

#[test]
fn frame_matches_css() {
    let (dark, light) = include_str!("../ui/style.css")
        .split_once(":root.light")
        .unwrap();
    for (is_light, rules) in [(false, dark), (true, light)] {
        for (key, color) in ["bg", "text", "line"]
            .into_iter()
            .zip(frame_colors(is_light))
        {
            let [r, g, b, _] = color.to_le_bytes();
            assert!(rules.contains(&format!("--{key}: #{r:02x}{g:02x}{b:02x};")));
        }
    }
}

fn frame_theme(window: &tao::window::Window, light: bool) {
    use tao::platform::windows::WindowExtWindows;
    use windows_sys::Win32::Graphics::Dwm::*;

    let [base, text, line] = frame_colors(light);
    for (attribute, value) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(!light)),
        (DWMWA_CAPTION_COLOR, base),
        (DWMWA_TEXT_COLOR, text),
        (DWMWA_BORDER_COLOR, line),
    ] {
        // SAFETY: this live Tao window owns the HWND. DWM copies a 32-bit
        // BOOL or COLORREF synchronously. Unsupported attributes are optional.
        unsafe {
            DwmSetWindowAttribute(
                window.hwnd() as _,
                attribute as u32,
                std::ptr::from_ref(&value).cast(),
                size_of_val(&value) as u32,
            );
        }
    }
}

fn main() {
    if let Some(code) = chroma::cooling::helper() {
        std::process::exit(code);
    }
    if let Some(code) = chroma::lease::helper() {
        std::process::exit(code);
    }
    if let Err(e) = run() {
        rfd::MessageDialog::new()
            .set_title(chroma::PRODUCT)
            .set_description(format!("Impossible d’ouvrir l’application.\n{e:#}"))
            .show();
    }
}

fn run() -> Result<()> {
    let bench = std::env::args().any(|a| a == "--bench");
    let smoke = bench || std::env::args().any(|a| a == "--self-test");
    let start_in_tray = std::env::args().any(|a| a == "--tray");
    let base = chroma::root()?;
    let update = base
        .parent()
        .filter(|_| !smoke)
        .map(close_request::Request::new);
    let event_loop = EventLoopBuilder::<Msg>::with_user_event().build();
    if !smoke {
        use windows_sys::Win32::{
            Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, WAIT_OBJECT_0},
            System::Threading::{CreateEventW, SetEvent, WaitForSingleObject},
        };
        let id: Vec<u16> = "Local\\RustCoreChroma.UI.v1\0".encode_utf16().collect();
        // One auto-reset event per interactive session. A second launch reopens the existing UI.
        let (h, exists) = unsafe {
            let h = CreateEventW(std::ptr::null(), 0, 0, id.as_ptr());
            (h, GetLastError() == ERROR_ALREADY_EXISTS)
        };
        anyhow::ensure!(!h.is_null(), "Événement Windows indisponible");
        if exists {
            unsafe {
                SetEvent(h);
                CloseHandle(h);
            }
            return Ok(());
        }
        let p = event_loop.create_proxy();
        let raw = h as usize;
        thread::spawn(move || unsafe {
            while WaitForSingleObject(raw as _, u32::MAX) == WAIT_OBJECT_0 {
                if p.send_event(Msg::Menu("open".into())).is_err() {
                    break;
                }
            }
            CloseHandle(raw as _);
        });
    }
    let bytes = include_bytes!("../assets/icon.rgba");
    let icon = Icon::from_rgba(bytes.to_vec(), 64, 64)?;
    let normal = LogicalSize::new(1360., 856.);
    let min = LogicalSize::new(800., 580.);
    let window = WindowBuilder::new()
        .with_title(chroma::PRODUCT)
        .with_window_icon(Some(icon))
        .with_visible(false)
        .with_inner_size(normal)
        .with_min_inner_size(min)
        .build(&event_loop)?;
    frame_theme(&window, false);
    let menu = Menu::new();
    for (id, label) in [
        ("open", "Ouvrir Chroma"),
        ("mini", "Mini-moniteur"),
        ("profiles", "Changer de profil…"),
        ("toggle", "Éteindre / rallumer les LED…"),
        ("sensors", "Températures"),
        ("trayQuit", "Quitter"),
    ] {
        if id == "trayQuit" {
            menu.append(&PredefinedMenuItem::separator())?;
        }
        menu.append(&MenuItem::with_id(id, label, true, None))?;
    }
    let tray = if !smoke {
        TrayIconBuilder::new()
            .with_tooltip(chroma::PRODUCT)
            .with_menu(Box::new(menu))
            .with_icon(tray_icon::Icon::from_rgba(bytes.to_vec(), 64, 64)?)
            .with_menu_on_left_click(false)
            .build()
            .ok()
    } else {
        None
    };
    // Explorer may not be ready at logon. Keep the application reachable.
    let mut tray_ready = tray
        .as_ref()
        .is_some_and(|t| t.set_tooltip(Some(chroma::PRODUCT)).is_ok());
    let hidden = smoke || (start_in_tray && tray_ready);
    if !hidden {
        window.set_visible(true);
    }
    let p = event_loop.create_proxy();
    MenuEvent::set_event_handler(Some(Arc::new(move |e: MenuEvent| {
        let _ = p.send_event(Msg::Menu(e.id().as_ref().to_owned()));
    })));
    let p = event_loop.create_proxy();
    TrayIconEvent::set_event_handler(Some(move |e| {
        if matches!(
            e,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = p.send_event(Msg::Menu("open".into()));
        }
    }));
    let mut context = WebContext::new(Some(base.join(if smoke {
        "WebView-Test"
    } else {
        "WebView"
    })));
    let proxy = event_loop.create_proxy();
    let dir = base.clone();
    let sensors_ready = !smoke && !bench && chroma::cooling::automatic_ready();
    let access = Arc::new(desktop_access::Permissions::new(sensors_ready));
    // The Windows prompt replaces the in-app prompt, never both. This only
    // inspects the current token and does not change the WebView's privileges.
    let needs_uac = !smoke && unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } == 0;
    let document = std::rc::Rc::new(embedded::Document::default());
    let navigation = document.clone();
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_html(HTML)
        .with_background_color((17, 20, 25, 255))
        .with_initialization_script(if sensors_ready {
            "window.chromaSensorsReady=true;"
        } else {
            "window.chromaSensorsReady=false;"
        })
        .with_initialization_script(if needs_uac {
            "window.chromaNeedsUac=true;"
        } else {
            "window.chromaNeedsUac=false;"
        })
        .with_initialization_script(if bench {
            "window.chromaSmoke=true;window.benchmark=true;"
        } else if smoke {
            "window.chromaSmoke=true;"
        } else if hidden {
            "window.trayStart=true;"
        } else if !tray_ready {
            "window.trayUnavailable=true;"
        } else {
            "window.chromaSmoke=false;"
        })
        .with_navigation_handler(move |url| navigation.allow_initial_load(&url))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_ipc_handler(move |req| {
            if !document.allow_ipc(req.uri()) {
                return;
            }
            let Ok(mut msg) = serde_json::from_str::<Value>(req.body()) else {
                return;
            };
            let Some(id) = msg["n"].as_u64() else { return };
            let a = msg["action"].as_str().unwrap_or_default();
            if a == "rgb.cancelProfile" {
                chroma::lighting::cancel_board_profile();
                return;
            }
            if a == "frameTheme" {
                if let Some(light) = msg["light"].as_bool() {
                    let _ = proxy.send_event(Msg::FrameTheme { light });
                }
                return;
            }
            if a == "smoke" && smoke {
                let _ = proxy.send_event(Msg::Smoke(msg["report"].to_string()));
                return;
            }
            if matches!(a, "mini" | "full" | "quit" | "hide" | "quitForUpdate") {
                let _ = proxy.send_event(Msg::Menu(a.to_owned()));
                return;
            }
            // Validate each command before scheduling it. CLI callers keep their
            // separate, explicit confirmation protocol.
            match access.check(&mut msg, smoke) {
                Ok(None) => {}
                decision => {
                    let result = decision
                        .map(Option::unwrap_or_default)
                        .map_err(|e| e.to_string());
                    let _ = proxy.send_event(Msg::Js(ipc_reply(id, result)));
                    return;
                }
            }
            let p = proxy.clone();
            let root = dir.clone();
            let access = Arc::clone(&access);
            thread::spawn(move || {
                let result = std::panic::catch_unwind(|| {
                    if smoke
                        && chroma::cooling::is_command(msg["action"].as_str().unwrap_or_default())
                    {
                        anyhow::bail!("Commande thermique désactivée pendant les tests.");
                    }
                    if msg["action"] == "access.session" {
                        let mut granted = access.open_session(|| {
                            chroma::dispatch(
                                &root,
                                &json!({"action":"cooling.connect","confirm":true}),
                                true,
                            )
                        })?;
                        granted["asus"] = chroma::lease::run(&json!({"action":"direct.status"}))?;
                        Ok(granted)
                    } else if !smoke
                        && matches!(
                            msg["action"].as_str(),
                            Some(
                                "aura_setup.status"
                                    | "aura_setup.install"
                                    | "sensors_setup.install"
                            )
                        )
                    {
                        chroma::lease::setup::from_desktop(&msg)
                    } else {
                        chroma::dispatch(&root, &msg, true)
                    }
                });
                let reply = match result {
                    Ok(Ok(v)) => Ok(v),
                    Ok(Err(e)) => Err(format!("{e:#}")),
                    Err(_) => Err("Erreur interne. Actualise les données.".into()),
                };
                let _ = p.send_event(Msg::Js(ipc_reply(id, reply)));
            });
        })
        .build(&window)?;
    if !smoke && std::env::args_os().skip(1).all(|arg| arg == "--tray") {
        chroma::check_at_startup();
    }
    let p = event_loop.create_proxy();
    thread::spawn(move || {
        loop {
            if let Ok(v) = std::panic::catch_unwind(chroma::monitored_sample)
                && p.send_event(Msg::Measure(v)).is_err()
            {
                break;
            }
            thread::sleep(Duration::from_secs(3));
        }
    });
    if smoke {
        let p = event_loop.create_proxy();
        thread::spawn(move || {
            if bench {
                thread::sleep(Duration::from_secs(40));
            }
            thread::sleep(Duration::from_secs(12));
            let _=p.send_event(Msg::Js(r#"window.chrome.webview.postMessage(JSON.stringify({n:1,action:"smoke",report:{ok:false,error:"Délai de rendu",state:document.readyState,app:typeof window.receive,title:document.title,body:document.body?.childElementCount,ipc:typeof window.ipc,flag:window.chromaSmoke}}))"#.into()));
            thread::sleep(Duration::from_secs(5));
            let _ = p.send_event(Msg::Smoke(
                json!({"ok":false,"error":"Délai WebView2"}).to_string(),
            ));
        });
    }
    let mut mini = false;
    let mut previous: Size = normal.into();
    event_loop.run(move |e, _, flow| {
        *flow = ControlFlow::Wait;
        match e {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                // The WebView owns the preferences and the pending save queue.
                // Route the result through the same hide / safe quit paths as the menu.
                let _ = view.evaluate_script(
                    "if (window.requestClose) window.requestClose(); else window.ipc.postMessage(JSON.stringify({n:0,action:window.trayUnavailable?'quit':'hide'}));"
                );
            }
            Event::UserEvent(Msg::FrameTheme { light }) => frame_theme(&window, light),
            Event::UserEvent(Msg::Js(s)) => {
                let _ = view.evaluate_script(&s);
            }
            Event::UserEvent(Msg::Smoke(data)) => {
                let _ = std::fs::write(
                    base.join(if bench {
                        "bench.json"
                    } else {
                        "self-test.json"
                    }),
                    data,
                );
                *flow = ControlFlow::Exit;
            }
            Event::UserEvent(Msg::Measure(v)) => {
                let read = |k: &str| {
                    v[k].as_f64()
                        .map(|n| format!("{n:.0} °C"))
                        .unwrap_or_else(|| "—".into())
                };
                if let Some(t) = &tray {
                    let tooltip = format!(
                        "RustCore Chroma\nCPU {} • GPU {} • Liquide {}",
                        read("cpu_temp"),
                        read("gpu_temp"),
                        read("liquid_temp")
                    );
                    let ready = t.set_tooltip(Some(tooltip)).is_ok();
                    if ready != tray_ready {
                        tray_ready = ready;
                        let _ = view.evaluate_script(&format!("window.trayUnavailable={}", !ready));
                    }
                }
                let _ = view.evaluate_script(&format!("window.onSample?.({v})"));
                if update.as_ref().is_some_and(|r| r.pending()) {
                    let _ = view.evaluate_script("window.prepareUpdate?.()");
                }
            }
            Event::UserEvent(Msg::Menu(s)) => {
                if s == "quitForUpdate" {
                    if update.as_ref().is_some_and(|r| r.consume_if_idle())
                        && chroma::cooling::shutdown().is_ok()
                    {
                        chroma::lighting::cancel_board_profile();
                        chroma::aura::shutdown();
                        *flow = ControlFlow::Exit;
                    }
                    return;
                }
                if s == "hide" && tray_ready {
                    window.set_visible(false);
                    let _ = view.evaluate_script("window.visibility?.(false)");
                    return;
                }
                if s == "trayQuit" {
                    // The editor may still have a delayed save or a final USB frame.
                    let _ = view.evaluate_script(
                        "if (window.requestClose) window.requestClose(true); else window.ipc.postMessage(JSON.stringify({n:0,action:'quit'}));",
                    );
                    return;
                }
                if s == "quit" {
                    if chroma::WRITES.load(std::sync::atomic::Ordering::SeqCst) == 0 {
                        if let Err(e) = chroma::cooling::shutdown() {
                            let message = json!(format!("{e:#} Vérifie la ventilation avant de quitter."));
                            let _ = view.evaluate_script(&format!("notify({message})"));
                            return;
                        }
                        chroma::lighting::cancel_board_profile();
                        chroma::aura::shutdown();
                        *flow = ControlFlow::Exit;
                    } else {
                        let _ = view.evaluate_script("window.busyQuit?.()");
                    }
                    return;
                }
                window.set_visible(true);
                window.set_minimized(false);
                window.set_focus();
                let next = s == "mini";
                if mini != next {
                    window.set_always_on_top(next);
                    if next {
                        previous = window.inner_size().into();
                        window.set_min_inner_size(Some(LogicalSize::new(370., 180.)));
                        window.set_inner_size(LogicalSize::new(445., 236.));
                    } else {
                        window.set_min_inner_size(Some(min));
                        window.set_inner_size(previous);
                    }
                    mini = next;
                }
                let _ = view.evaluate_script(&format!("window.trayAction?.({})", json!(s)));
            }
            _ => (),
        }
    })
}
