//! Wallpaper mode (Windows, off until asked for): the globe drawn on the desktop of the main
//! display, behind the icons, where it can be dragged and hovered like the one in the app.
//!
//! It must cost close to nothing while nobody can see it. The page draws and looks up connections
//! only while the desktop is showing; the moment a window covers it, it stops both. Reading the
//! mouse needs a system-wide hook, so that is on only while the desktop is showing and no game is
//! running.
//!
//! The desktop layer belongs to Explorer. When Explorer restarts it takes the window with it, so
//! one loop keeps putting things back the way the setting says.

use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use tauri::AppHandle;

/// What every wallpaper window's label starts with. See `Wallpaper::label`.
#[cfg_attr(not(windows), allow(dead_code))]
const LABEL: &str = "wallpaper";
#[cfg_attr(not(windows), allow(dead_code))]
const PAGE: &str = "wallpaper.html";
/// The setting is a file: there when wallpaper mode is on.
const FLAG: &str = "wallpaper-on";
/// The page hears this, with `true` when the desktop is showing and `false` when it is covered.
#[cfg_attr(not(windows), allow(dead_code))]
const EVENT: &str = "wallpaper-active";

#[derive(Default)]
pub struct Wallpaper {
    /// The window is on the desktop.
    showing: AtomicBool,
    /// The desktop is showing, so the page is drawing.
    active: AtomicBool,
    /// The page is being sent the mouse.
    interactive: AtomicBool,
    /// How many windows Explorer has taken so far.
    lost: AtomicU32,
}

impl Wallpaper {
    /// The label of the window in use. When Explorer restarts it destroys the window but the
    /// app keeps a dead entry under the old label that can be neither reused nor removed, so each
    /// replacement gets the next number.
    #[cfg_attr(not(windows), allow(dead_code))]
    fn label(&self) -> String {
        format!("{LABEL}-{}", self.lost.load(Ordering::Relaxed))
    }
}

/// What the app's Desktop wallpaper section shows.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// False where wallpaper mode isn't built: every OS but Windows.
    pub supported: bool,
    /// The setting.
    pub on: bool,
    /// The globe is on the desktop right now.
    pub showing: bool,
}

fn flag(app: &AppHandle) -> std::path::PathBuf {
    crate::app_dir(app).join(FLAG)
}

fn status(app: &AppHandle) -> Status {
    use tauri::Manager;
    let w = app.state::<Arc<Wallpaper>>();
    Status { supported: cfg!(windows), on: flag(app).exists(), showing: w.showing.load(Ordering::Relaxed) }
}

#[tauri::command]
pub fn wallpaper_status(app: AppHandle) -> Status {
    status(&app)
}

/// Turns wallpaper mode on or off. The loop acts on it within a second.
#[tauri::command]
pub fn wallpaper_set(app: AppHandle, on: bool) -> Result<Status, String> {
    let path = flag(&app);
    if on {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, b"").map_err(|e| e.to_string())?;
    } else if path.exists() {
        std::fs::remove_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(Status { on, ..status(&app) })
}

/// Asked by the page when it loads, since it may have missed the event.
#[tauri::command]
pub fn wallpaper_active(app: AppHandle) -> bool {
    use tauri::Manager;
    app.state::<Arc<Wallpaper>>().active.load(Ordering::Relaxed)
}

/// The page reports the scale it was drawn at. Windows can add a text-size factor on top of the
/// display's scale; the mouse is sent in the display's scale alone, so every click would land
/// off by that factor. Zooming the page back out makes the two agree.
#[tauri::command]
pub fn wallpaper_fit(app: AppHandle, dpr: f64) -> Result<(), String> {
    use tauri::Manager;
    let label = app.state::<Arc<Wallpaper>>().label();
    let Some(w) = app.get_webview_window(&label) else { return Ok(()) };
    let scale = w.scale_factor().map_err(|e| e.to_string())?;
    if dpr > 0.0 && (dpr / scale - 1.0).abs() > 0.02 {
        w.set_zoom(scale / dpr).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Registers the state and, on Windows, starts the loop that keeps the desktop as the setting says.
pub fn start(app: &AppHandle) {
    use tauri::Manager;
    let state = Arc::new(Wallpaper::default());
    app.manage(state.clone());
    #[cfg(windows)]
    {
        let app = app.clone();
        std::thread::spawn(move || {
            let mut game = None;
            loop {
                if let Err(e) = keep(&app, &state, &mut game) {
                    eprintln!("wallpaper: {e}");
                }
                std::thread::sleep(std::time::Duration::from_secs(1));
            }
        });
    }
}

/// How long one look for a running game is trusted. Looking means listing every process.
#[cfg(windows)]
const GAME_CHECK: std::time::Duration = std::time::Duration::from_secs(5);

/// One pass: the window made and put on the desktop when the setting is on, taken away when it is
/// off, made again when Explorer took it, and told whether anyone can see it.
#[cfg(windows)]
fn keep(app: &AppHandle, state: &Wallpaper, game: &mut Option<(bool, std::time::Instant)>) -> Result<(), String> {
    use tauri::{Emitter, Manager, WebviewUrl, WebviewWindowBuilder};
    use tauri_plugin_wallpaper::{AttachRequest, WallpaperExt};
    let label = state.label();
    let window = app.get_webview_window(&label);
    let gone = |state: &Wallpaper| {
        state.showing.store(false, Ordering::Relaxed);
        state.active.store(false, Ordering::Relaxed);
        state.interactive.store(false, Ordering::Relaxed);
    };
    if !flag(app).exists() {
        if let Some(w) = window {
            let _ = app.wallpaper().detach_window(&w);
            let _ = w.destroy();
        }
        gone(state);
        return Ok(());
    }
    let w = match window {
        Some(w) if app.wallpaper().is_attached(&label) => w,
        // Still listed but no longer on the desktop: Explorer restarted and took it. Start over
        // next pass under the next label.
        Some(w) => {
            let _ = w.destroy();
            state.lost.fetch_add(1, Ordering::Relaxed);
            gone(state);
            return Ok(());
        }
        None => {
            // Monitors are read through the main window. Without it the app is on its way out.
            let Some(main) = app.get_webview_window("main") else { return Ok(()) };
            let Some(monitor) = main.primary_monitor().map_err(|e| e.to_string())?.and_then(|m| m.name().cloned()) else { return Ok(()) };
            let w = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(PAGE.into()))
                .title("Rig Doctor Wallpaper")
                .decorations(false)
                .resizable(false)
                .shadow(false)
                .skip_taskbar(true)
                .focused(false)
                .focusable(false)
                .background_color(tauri::webview::Color(0, 0, 0, 255))
                .build()
                .map_err(|e| e.to_string())?;
            // The mouse stays off until the desktop is known to be showing.
            if let Err(e) = app.wallpaper().attach(AttachRequest::new(&label).with_monitor(&monitor)) {
                let _ = w.destroy();
                return Err(format!("attach: {e}"));
            }
            gone(state);
            // Attaching finishes on the main thread: look again next pass.
            return Ok(());
        }
    };
    state.showing.store(true, Ordering::Relaxed);

    let visible = app.wallpaper().visibility().map_err(|e| e.to_string())?.iter().any(|m| m.visible && m.window_labels.contains(&label));
    if state.active.swap(visible, Ordering::Relaxed) != visible {
        let _ = w.emit(EVENT, visible);
    }
    if visible && game.is_none_or(|(_, at)| at.elapsed() >= GAME_CHECK) {
        *game = Some((crate::panel::running_game().is_some(), std::time::Instant::now()));
    }
    let interactive = visible && !game.is_some_and(|(running, _)| running);
    if state.interactive.swap(interactive, Ordering::Relaxed) != interactive {
        // The mouse only. The plugin's own switch would hook the keyboard as well, and a wallpaper
        // has no business reading keys.
        let hwnd = w.hwnd().map_err(|e| e.to_string())?.0 as isize;
        w.run_on_main_thread(move || {
            if let Err(e) = as_wallpaper::set_input(hwnd, as_wallpaper::InputOptions { mouse: interactive, keyboard: false }) {
                eprintln!("wallpaper: input: {e}");
            }
        })
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}
