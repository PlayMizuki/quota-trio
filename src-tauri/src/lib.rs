mod antigravity_api;
mod antigravity_quota;
mod app_server;
mod claude_quota;
mod claude_status;
mod deepseek;
mod gemini_usage;
mod orb_window;
mod quota;
mod service;
mod session;
mod storage;
mod token_usage;

use serde_json::{json, Value};
use service::Hub;
use std::{
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};
use storage::Settings;
use tauri::{
    menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, State, WebviewWindow,
};
use token_usage::{ClaudeLog, CodexLog, UsageReport, UsageScanner};
type Shared = Arc<Hub>;
type Scanners = Arc<(
    Mutex<UsageScanner<CodexLog>>,
    Mutex<UsageScanner<ClaudeLog>>,
)>;
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

#[tauri::command]
fn initial(hub: State<'_, Shared>) -> (Settings, [service::Reading; 4]) {
    (hub.settings(), hub.readings())
}

#[tauri::command]
fn refresh(hub: State<'_, Shared>, index: Option<usize>) {
    hub.refresh(index)
}

#[tauri::command]
async fn usage(
    hub: State<'_, Shared>,
    scanners: State<'_, Scanners>,
    index: usize,
    kind: String,
) -> Result<UsageReport, String> {
    if index == 3 {
        return tauri::async_runtime::spawn_blocking(move || deepseek::usage(&kind))
            .await
            .map_err(|_| "Unable to read usage".to_string())?;
    }
    if index > 2 {
        return Err("Unsupported source".into());
    }
    let rows = hub.readings();
    let snap = &rows[index].snapshot;
    let window = match kind.as_str() {
        "weekly" => snap.long_window.as_ref().filter(|w| w.kind == "weekly"),
        "five-hour" => snap.five_hour.as_ref(),
        _ => None,
    };
    let now = now_ms();
    let (start, used, rolling) = token_usage::bounds(
        window,
        &kind,
        now,
        snap.observed_at_ms,
        hub.settings().intervals[index],
    )?;
    if index == 2 {
        let dir = hub.roots[2].join("conversations");
        return tauri::async_runtime::spawn_blocking(move || {
            gemini_usage::report(&dir, &kind, start, now, used, rolling)
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    let end = now;
    let path = hub.roots[index].clone();
    let scanners = scanners.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut report = if index == 0 {
            scanners
                .0
                .lock()
                .unwrap()
                .report(&path, &kind, start, end, used)
        } else {
            scanners
                .1
                .lock()
                .unwrap()
                .report(&path.join("projects"), &kind, start, end, used)
        };
        report.rolling = rolling;
        report
    })
    .await
    .map_err(|e| e.to_string())
}

fn show(app: &AppHandle, page: &str) -> tauri::Result<()> {
    let Some(main) = app.get_webview_window("main") else {
        return Ok(());
    };
    let prefs = app.state::<Shared>().settings();
    if prefs.mini {
        orb_window::expand(app)?;
        orb_window::position_panel(app)?;
    }
    main.set_always_on_top(prefs.pin || prefs.mini)?;
    main.unminimize()?;
    main.emit("page", page)?;
    main.show()?;
    main.set_focus()
}

#[tauri::command]
fn drag_pair(app: AppHandle) -> Result<(), String> {
    let bar = app.get_webview_window("orb").ok_or("Missing bar")?;
    bar.start_dragging().map_err(|e| e.to_string())
}
#[tauri::command]
fn toggle_main_window(app: AppHandle) -> Result<(), String> {
    let main = app.get_webview_window("main").ok_or("Missing panel")?;
    if main.is_visible().unwrap_or(false) && !main.is_minimized().unwrap_or(false) {
        main.hide()
    } else {
        show(&app, "home")
    }
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn update(app: AppHandle, key: String, value: Value) -> Result<Settings, String> {
    let hub = app.state::<Shared>();
    let (old, new) = {
        let mut prefs = hub.prefs.lock().map_err(|_| "Settings unavailable")?;
        let mut fields = serde_json::to_value(&*prefs).map_err(|e| e.to_string())?;
        *fields.get_mut(&key).ok_or("Unknown preference")? = value;
        let new = serde_json::from_value::<Settings>(fields)
            .map_err(|e| e.to_string())?
            .sanitize();
        new.save()?;
        (std::mem::replace(&mut *prefs, new.clone()), new)
    };
    app.emit("prefs", &new).map_err(|e| e.to_string())?;
    for i in 0..4 {
        if old.intervals[i] != new.intervals[i] {
            hub.interval_changed(i);
        }
    }
    if let Some(orb) = app.get_webview_window("orb") {
        if new.mini != old.mini {
            if new.mini {
                orb.show().map_err(|e| e.to_string())?;
            } else {
                if !app
                    .get_webview_window("main")
                    .is_some_and(|p| p.is_visible().unwrap_or(false))
                {
                    show(&app, "home").map_err(|e| e.to_string())?;
                }
                orb.hide().map_err(|e| e.to_string())?;
            }
        }
        if !new.dock {
            let _ = orb_window::expand(&app);
        }
    }
    if let Some(main) = app.get_webview_window("main") {
        main.set_always_on_top(new.pin || new.mini)
            .map_err(|e| e.to_string())?;
    }
    if let Some(tray) = app.tray_by_id("trio") {
        if new.hide_balance {
            let _ = tray.set_tooltip(Some("Quota Trio"));
        }
        if let Ok(menu) = actions(&app) {
            let _ = tray.set_menu(Some(menu));
        }
    }
    Ok(new)
}

#[tauri::command]
fn tooltip(app: AppHandle, text: String) {
    if let Some(tray) = app.tray_by_id("trio") {
        // A pre-toggle message may still be in the IPC queue.
        let safe = if app.state::<Shared>().settings().hide_balance {
            "Quota Trio".to_owned()
        } else {
            text.chars().take(120).collect::<String>()
        };
        let _ = tray.set_tooltip(Some(safe));
    }
}

fn actions(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let s = app.state::<Shared>().settings();
    let zh = s.language == "zh-CN";
    let label = |cn: &'static str, en: &'static str| if zh { cn } else { en };
    let item = |id: &str, txt: &str| MenuItem::with_id(app, id, txt, true, None::<&str>);
    let open = item("overview", label("额度总览", "Overview"))?;
    let hour = CheckMenuItem::with_id(
        app,
        "five-hour",
        label("显示 5 小时剩余", "Show 5-hour quota"),
        true,
        s.mode == "five-hour",
        None::<&str>,
    )?;
    let week = CheckMenuItem::with_id(
        app,
        "weekly",
        label("显示每周剩余", "Show weekly quota"),
        true,
        s.mode == "weekly",
        None::<&str>,
    )?;
    let mini = CheckMenuItem::with_id(
        app,
        "mini",
        label("显示悬浮条", "Floating bar"),
        true,
        s.mini,
        None::<&str>,
    )?;
    let privacy = CheckMenuItem::with_id(
        app,
        "hide_balance",
        label("隐藏 DeepSeek 金额", "Hide DeepSeek amounts"),
        true,
        s.hide_balance,
        None::<&str>,
    )?;
    let refresh = item("sync", label("刷新全部", "Refresh all"))?;
    let settings = item("settings", label("设置", "Settings"))?;
    let quit = item("exit", label("退出 Quota Trio", "Quit Quota Trio"))?;
    let sep = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    Menu::with_items(
        app,
        &[
            &open, &refresh, &sep, &hour, &week, &mini, &privacy, &sep2, &settings, &quit,
        ],
    )
}

#[tauri::command]
fn popup(window: WebviewWindow, app: AppHandle) -> Result<(), String> {
    let menu = actions(&app).map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())?;
    window.popup_menu(&menu).map_err(|e| e.to_string())
}
#[tauri::command]
fn quit(app: AppHandle) {
    app.state::<Shared>().stop();
    app.exit(0)
}

fn place(app: &AppHandle) -> tauri::Result<()> {
    let Some(orb) = app.get_webview_window("orb") else {
        return Ok(());
    };
    let size = orb.outer_size()?;
    let p = orb.outer_position()?;
    if (p.x == 0 && p.y == 0)
        || !app.available_monitors()?.iter().any(|m| {
            let a = m.work_area();
            p.x >= a.position.x - 10
                && p.y >= a.position.y
                && p.x + size.width as i32 <= a.position.x + a.size.width as i32 + 10
                && p.y + size.height as i32 <= a.position.y + a.size.height as i32
        })
    {
        if let Some(m) = app.primary_monitor()? {
            let a = m.work_area();
            let gap = (24. * m.scale_factor()).round() as i32;
            orb.set_position(tauri::PhysicalPosition::new(
                a.position.x + a.size.width as i32 - size.width as i32 - gap,
                a.position.y + a.size.height as i32 - size.height as i32 - gap,
            ))?;
        }
    }
    if app.state::<Shared>().settings().mini {
        orb.show()?;
    } else {
        show(app, "home")?;
    }
    Ok(())
}

pub fn run() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--claude-statusline")) {
        claude_status::statusline();
        return;
    }
    let hub = Hub::new();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            let _ = show(app, "home");
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(tauri_plugin_window_state::StateFlags::POSITION)
                .build(),
        )
        .manage(hub)
        .manage(Scanners::default())
        .manage(Arc::new(orb_window::OrbWindowState::default()))
        .on_menu_event(|app, event| match event.id.as_ref() {
            "overview" => {
                let _ = show(app, "home");
            }
            "settings" => {
                let _ = show(app, "settings");
            }
            "sync" => app.state::<Shared>().refresh(None),
            "hide_balance" => {
                let hide = !app.state::<Shared>().settings().hide_balance;
                let _ = update(app.clone(), "hide_balance".into(), json!(hide));
            }
            "five-hour" | "weekly" => {
                let _ = update(app.clone(), "mode".into(), json!(event.id.as_ref()));
            }
            "mini" => {
                let enabled = !app.state::<Shared>().settings().mini;
                let _ = update(app.clone(), "mini".into(), json!(enabled));
            }
            "exit" => quit(app.clone()),
            _ => {}
        })
        .setup(|app| {
            let handle = app.handle();
            TrayIconBuilder::with_id("trio")
                .icon(app.default_window_icon().unwrap().clone())
                .tooltip("Quota Trio")
                .menu(&actions(handle)?)
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        let _ = show(tray.app_handle(), "home");
                    }
                })
                .build(app)?;
            place(handle)?;
            orb_window::start(
                handle.clone(),
                app.state::<Arc<orb_window::OrbWindowState>>()
                    .inner()
                    .clone(),
            );
            app.state::<Shared>().inner().start(handle);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            initial,
            claude_status::claude_settings_example,
            refresh,
            usage,
            drag_pair,
            toggle_main_window,
            update,
            tooltip,
            popup,
            quit,
            orb_window::get_orb_dock,
            orb_window::apply_orb_region,
            orb_window::start_orb_drag
        ])
        .on_window_event(|w, e| match e {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                if w.label() == "main" {
                    let _ = w.hide();
                } else {
                    let _ = update(w.app_handle().clone(), "mini".into(), json!(false));
                }
            }
            tauri::WindowEvent::Focused(false) if w.label() == "main" => {
                let app = w.app_handle().clone();
                thread_hide(app);
            }
            _ => {}
        })
        .run(tauri::generate_context!())
        .expect("Unable to start Quota Trio");
}

// A click on the bar gives it focus before its click handler can close the panel.
fn thread_hide(app: AppHandle) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(180));
        let prefs = app.state::<Shared>().settings();
        if prefs.pin || !prefs.mini {
            return;
        }
        if app
            .get_webview_window("orb")
            .is_some_and(|o| o.is_focused().unwrap_or(false))
        {
            return;
        }
        if let Some(p) = app.get_webview_window("main") {
            if !p.is_focused().unwrap_or(true) {
                let _ = p.hide();
            }
        }
    });
}
