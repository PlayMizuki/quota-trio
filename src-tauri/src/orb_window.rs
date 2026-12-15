use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition, State, WebviewWindow};

pub struct OrbWindowState(pub Mutex<String>);
impl Default for OrbWindowState {
    fn default() -> Self {
        Self(Mutex::new("none".into()))
    }
}

#[tauri::command]
pub fn get_orb_dock(state: State<'_, Arc<OrbWindowState>>) -> String {
    state
        .0
        .lock()
        .map(|side| side.clone())
        .unwrap_or_else(|_| "none".into())
}

fn dock_side(x: i32, width: u32, left: i32, screen_width: u32, threshold: i32) -> &'static str {
    if x <= left + threshold {
        "left"
    } else if x as i64 + width as i64 >= left as i64 + screen_width as i64 - threshold as i64 {
        "right"
    } else {
        "none"
    }
}

fn set_dock(window: &WebviewWindow, state: &OrbWindowState, side: &str) -> tauri::Result<()> {
    let current = state
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if current.as_str() == side {
        return Ok(());
    }
    drop(current);
    let position = window.outer_position()?;
    let scale = window.scale_factor()?;
    let mut x = position.x;
    let mut y = position.y;
    if side != "none" {
        if let Some(monitor) = window.current_monitor()? {
            let area = monitor.work_area();
            x = if side == "left" {
                area.position.x - (4.0 * scale).round() as i32
            } else {
                area.position.x + area.size.width as i32 - (310.0 * scale).round() as i32
            };
            y = y.clamp(
                area.position.y,
                area.position.y + (area.size.height as i32 - (52.0 * scale).round() as i32).max(0),
            );
        }
    }
    window.set_position(PhysicalPosition::new(x, y))?;
    *state
        .0
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = side.into();
    window.emit("orb-dock-updated", side)?;
    Ok(())
}

#[tauri::command]
pub fn apply_orb_region(
    window: WebviewWindow,
    state: State<'_, Arc<OrbWindowState>>,
    side: String,
) -> Result<(), String> {
    if window.label() != "orb" {
        return Err("Only the orb has a shaped region".into());
    }
    let current = state
        .0
        .lock()
        .map_err(|_| "orb region lock poisoned")?
        .clone();
    // Ignore acknowledgements from an older paint if hover/docking changed again.
    if current.as_str() != side {
        return Ok(());
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, SetWindowRgn};
        let scale = window.scale_factor().map_err(|e| e.to_string())?;
        let px = |value: f64| (value * scale).round() as i32;
        let hwnd = window.hwnd().map_err(|e| e.to_string())?.0;
        unsafe {
            let (x1, x2, round) = match side.as_str() {
                "left" => (4., 16., 12.),
                "right" => (298., 310., 12.),
                _ => (4., 310., 42.),
            };
            let region = CreateRoundRectRgn(
                px(x1),
                px(5.),
                px(x2) + 1,
                px(47.) + 1,
                px(round),
                px(round),
            );
            if region.is_null() {
                return Err(std::io::Error::last_os_error().to_string());
            }
            if SetWindowRgn(hwnd, region, 1) == 0 {
                DeleteObject(region);
                return Err(std::io::Error::last_os_error().to_string());
            }
            // Windows owns and frees the region after a successful SetWindowRgn.
        }
    }
    Ok(())
}

#[tauri::command]
pub fn start_orb_drag(
    window: WebviewWindow,
    state: State<'_, Arc<OrbWindowState>>,
) -> Result<(), String> {
    if window.label() != "orb" {
        return Err("Only the orb can be dragged by this command".into());
    }
    set_dock(&window, &state, "none").map_err(|e| e.to_string())?;
    window.start_dragging().map_err(|e| e.to_string())
}

pub fn expand(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("orb") {
        set_dock(&window, &app.state::<Arc<OrbWindowState>>(), "none")?;
    }
    Ok(())
}

pub fn position_panel(app: &AppHandle) -> tauri::Result<()> {
    let (Some(orb), Some(panel)) = (
        app.get_webview_window("orb"),
        app.get_webview_window("main"),
    ) else {
        return Ok(());
    };
    let Some(monitor) = orb.current_monitor()? else {
        return Ok(());
    };
    let area = monitor.work_area();
    let position = orb.outer_position()?;
    let orb_size = orb.outer_size()?;
    let panel_size = panel.outer_size()?;
    let gap = (8.0 * monitor.scale_factor()).round() as i32;
    let right = area.position.x + area.size.width as i32;
    let bottom = area.position.y + area.size.height as i32;
    let x_right = position.x + orb_size.width as i32 + gap;
    let x_left = position.x - panel_size.width as i32 - gap;
    let on_right = x_right + panel_size.width as i32 <= right;
    let beside = on_right || x_left >= area.position.x;
    let x = if on_right {
        x_right
    } else if beside {
        x_left
    } else {
        position.x
    };
    let x = x.clamp(
        area.position.x,
        (right - panel_size.width as i32).max(area.position.x),
    );
    let y = (if beside {
        position.y + orb_size.height as i32 / 2 - panel_size.height as i32 / 2
    } else if position.y + orb_size.height as i32 + gap + panel_size.height as i32 <= bottom {
        position.y + orb_size.height as i32 + gap
    } else {
        position.y - panel_size.height as i32 - gap
    })
    .clamp(
        area.position.y,
        (bottom - panel_size.height as i32).max(area.position.y),
    );
    let target = PhysicalPosition::new(x, y);
    if panel.outer_position()? != target {
        panel.set_position(target)?;
    }
    Ok(())
}

fn pointer_over(window: &WebviewWindow, state: &OrbWindowState) -> bool {
    #[cfg(windows)]
    {
        let mut cursor = windows_sys::Win32::Foundation::POINT { x: 0, y: 0 };
        if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor) } == 0 {
            return false;
        }
        if let (Ok(position), Ok(size)) = (window.outer_position(), window.outer_size()) {
            let side = state.0.lock().map(|side| side.clone()).unwrap_or_default();
            let scale = window.scale_factor().unwrap_or(1.0);
            let local_x = (cursor.x - position.x) as f64 / scale;
            let local_y = (cursor.y - position.y) as f64 / scale;
            return if side == "left" {
                (4.0..16.0).contains(&local_x) && (5.0..47.0).contains(&local_y)
            } else if side == "right" {
                (298.0..310.0).contains(&local_x) && (5.0..47.0).contains(&local_y)
            } else {
                cursor.x >= position.x
                    && cursor.x < position.x + size.width as i32
                    && cursor.y >= position.y
                    && cursor.y < position.y + size.height as i32
            };
        }
    }
    false
}

fn tick(app: &AppHandle, state: &OrbWindowState) {
    let Some(window) = app.get_webview_window("orb") else {
        return;
    };
    if !window.is_visible().unwrap_or(false) {
        return;
    }
    let panel_open = app.get_webview_window("main").is_some_and(|panel| {
        panel.is_visible().unwrap_or(false) && !panel.is_minimized().unwrap_or(false)
    });
    if panel_open
        || !app
            .state::<Arc<crate::service::Hub>>()
            .prefs
            .lock()
            .unwrap()
            .dock
        || pointer_over(&window, state)
    {
        let _ = set_dock(&window, state, "none");
        if panel_open {
            let _ = position_panel(app);
        }
        return;
    }
    #[cfg(windows)]
    if unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(1) } < 0 {
        return;
    }
    let (Ok(position), Ok(size), Ok(Some(monitor))) = (
        window.outer_position(),
        window.outer_size(),
        window.current_monitor(),
    ) else {
        return;
    };
    let area = monitor.work_area();
    let threshold = (8.0 * monitor.scale_factor()).round() as i32;
    let side = dock_side(
        position.x,
        size.width,
        area.position.x,
        area.size.width,
        threshold,
    );
    if let Err(error) = set_dock(&window, state, side) {
        eprintln!("Unable to dock orb: {error}");
    }
}

pub fn start(app: AppHandle, state: Arc<OrbWindowState>) {
    thread::spawn(move || loop {
        thread::sleep(Duration::from_millis(200));
        if app.get_webview_window("orb").is_none() {
            break;
        }
        let tick_app = app.clone();
        let tick_state = state.clone();
        // Serialize docking with synchronous IPC commands on the UI thread.
        // Never hold state locks while dispatching native window operations.
        if app
            .run_on_main_thread(move || tick(&tick_app, &tick_state))
            .is_err()
        {
            break;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::dock_side;
    #[test]
    fn detects_only_horizontal_edges_and_negative_monitor_origins() {
        assert_eq!(dock_side(0, 76, 0, 1920, 8), "left");
        assert_eq!(dock_side(1839, 76, 0, 1920, 8), "right");
        assert_eq!(dock_side(500, 76, 0, 1920, 8), "none");
        assert_eq!(dock_side(-1920, 76, -1920, 1920, 8), "left");
        assert_eq!(dock_side(-80, 76, -1920, 1920, 8), "right");
    }
}
