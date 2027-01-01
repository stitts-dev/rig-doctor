//! Wallpaper mode (Windows, on from the first start): the globe drawn on the desktop of the main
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
/// There when it was turned off, so off can be told from never decided.
const OFF: &str = "wallpaper-off";
/// Files an earlier version leaves behind once it has been used.
const USED: [&str; 3] = ["config.json", "geo-cache.json", "geoip"];
/// The page hears this, with `true` when the desktop is showing and `false` when it is covered.
#[cfg_attr(not(windows), allow(dead_code))]
const EVENT: &str = "wallpaper-active";
/// The page hears this from the deck's Globe key, with `true` for Home and `false` for World.
const VIEW: &str = "wallpaper-view";

#[derive(Default)]
pub struct Wallpaper {
    /// The window is on the desktop.
    showing: AtomicBool,
    /// The desktop is showing, so the page is drawing.
    active: AtomicBool,
    /// The page is being sent the mouse.
    interactive: AtomicBool,
    /// The page is on Home, not World.
    home: AtomicBool,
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
    let s = set(&app, on)?;
    // Turned off from its own menu with the window closed, the app would be gone from sight.
    if !on {
        use tauri::Manager;
        if app.get_webview_window("main").is_some_and(|w| !w.is_visible().unwrap_or(true)) {
            wallpaper_open_app(app)?;
        }
    }
    Ok(s)
}

/// The setting alone. The deck's Globe key uses it: a key press must not bring up a window.
pub fn set(app: &AppHandle, on: bool) -> Result<Status, String> {
    write(&crate::app_dir(app), on).map_err(|e| e.to_string())?;
    tray_shows(app, Some(on), None);
    Ok(Status { on, ..status(app) })
}

fn write(dir: &std::path::Path, on: bool) -> std::io::Result<()> {
    let (yes, no) = if on { (FLAG, OFF) } else { (OFF, FLAG) };
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(yes), b"")?;
    if dir.join(no).exists() {
        std::fs::remove_file(dir.join(no))?;
    }
    Ok(())
}

/// Decides the setting once, before anything else writes to the folder: on for a new install. Where
/// the app was used before without the wallpaper it stays off, since it may have been turned off.
/// True on the very first start.
pub fn settle(dir: &std::path::Path) -> bool {
    if dir.join(FLAG).exists() || dir.join(OFF).exists() {
        return false;
    }
    let new = !USED.iter().any(|f| dir.join(f).exists());
    if let Err(e) = write(dir, new) {
        eprintln!("wallpaper: {e}");
    }
    new
}

/// Whether the app's own window stays closed when it starts. It does wherever there is an icon by the
/// clock to open it from, except on the very first start, when an app that showed no window would
/// look broken, and when the window is asked for by name.
pub fn starts_closed(tray: bool, first: bool, args: &[String]) -> bool {
    let has = |flag: &str| args.iter().any(|a| a == flag);
    !has(WINDOW_FLAG) && (has(crate::panel::BACKGROUND_FLAG) || (tray && !first))
}

/// Starts the app with its window open: for testing.
pub const WINDOW_FLAG: &str = "--window";

/// Opens the window after all if the wallpaper hasn't come up by now: the app must never be
/// running with nothing to see.
#[cfg(windows)]
pub fn or_window(app: &AppHandle, quietly: bool) {
    use tauri::Manager;
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(30));
        if on(&app) && !app.state::<Arc<Wallpaper>>().showing.load(Ordering::Relaxed) {
            // At sign-in only its taskbar button comes back: the window is still minimized.
            let _ = match app.get_webview_window("main") {
                Some(main) if quietly => main.show().map_err(|e| e.to_string()),
                _ => wallpaper_open_app(app),
            };
        }
    });
}

/// The page says which of its views is up.
#[tauri::command]
pub fn wallpaper_view(app: AppHandle, window: tauri::WebviewWindow, home: bool) {
    use tauri::Manager;
    let w = app.state::<Arc<Wallpaper>>();
    // A window Explorer took may still have a word to say. Only the one in use counts.
    if window.label() == w.label() {
        w.home.store(home, Ordering::Relaxed);
    }
}

pub fn at_home(app: &AppHandle) -> bool {
    use tauri::Manager;
    app.state::<Arc<Wallpaper>>().home.load(Ordering::Relaxed)
}

/// World to Home and back, or the wallpaper itself when it is off.
pub fn flip(app: &AppHandle) -> Result<(), String> {
    use tauri::{Emitter, Manager};
    if !on(app) {
        return set(app, true).map(drop);
    }
    let w = app.state::<Arc<Wallpaper>>();
    app.emit_to(w.label(), VIEW, !w.home.load(Ordering::Relaxed)).map_err(|e| e.to_string())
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

/// Whether wallpaper mode is on. While it is, the app lives in the tray: its window hides when
/// closed, and starts hidden at sign-in, since the desktop itself is the app's face.
pub fn on(app: &AppHandle) -> bool {
    cfg!(windows) && flag(app).exists()
}

/// The ticks in the menu of the icon by the clock.
#[cfg_attr(not(windows), allow(dead_code))]
struct Checks {
    wallpaper: tauri::menu::CheckMenuItem<tauri::Wry>,
    startup: tauri::menu::CheckMenuItem<tauri::Wry>,
}

/// Has the icon's menu tick what is on now, wherever it was changed from. None is left as it was.
pub fn tray_shows(app: &AppHandle, wallpaper: Option<bool>, startup: Option<bool>) {
    use tauri::Manager;
    let Some(checks) = app.try_state::<Checks>() else { return };
    for (item, on) in [(&checks.wallpaper, wallpaper), (&checks.startup, startup)] {
        if let Some(on) = on {
            let _ = item.set_checked(on);
        }
    }
}

/// Whether the app has its icon by the clock, so its window can be put away and got back.
pub fn has_tray(app: &AppHandle) -> bool {
    app.tray_by_id("main").is_some()
}

/// The tray icon: a click brings the app's window back, and its menu opens or quits the app.
/// It is how a hidden window is reached, so it is there whether or not wallpaper mode is on.
#[cfg(windows)]
pub fn tray(app: &AppHandle) -> tauri::Result<()> {
    use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
    use tauri::Manager;
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    let checks = Checks {
        wallpaper: CheckMenuItem::with_id(app, "wallpaper", "Desktop wallpaper", true, on(app), None::<&str>)?,
        // A dev build can't be started at sign-in. What it is now is filled in below.
        startup: CheckMenuItem::with_id(app, "startup", "Start with Windows", !cfg!(debug_assertions), false, None::<&str>)?,
    };
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", "Open Rig Doctor", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &checks.wallpaper,
            &MenuItem::with_id(app, "view", "Switch World and Home", true, None::<&str>)?,
            &checks.startup,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?,
        ],
    )?;
    app.manage(checks);
    // Asking Windows takes a moment, so nothing waits for it.
    let ask = app.clone();
    std::thread::spawn(move || tray_shows(&ask, None, crate::panel::autostart().ok()));
    let mut tray = TrayIconBuilder::with_id("main").tooltip("Rig Doctor").menu(&menu).show_menu_on_left_click(false);
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.on_menu_event(|app, e| match e.id.as_ref() {
        "open" => drop(wallpaper_open_app(app.clone())),
        "wallpaper" => {
            let want = !on(app);
            if let Err(e) = set(app, want) {
                eprintln!("wallpaper: {e}");
                tray_shows(app, Some(!want), None);
            }
        }
        "view" => {
            if let Err(e) = flip(app) {
                eprintln!("wallpaper: {e}");
            }
        }
        "startup" => {
            let app = app.clone();
            std::thread::spawn(move || {
                let done = crate::panel::autostart().and_then(|on| crate::panel::set_autostart(!on));
                if let Err(e) = done {
                    eprintln!("startup: {e}");
                }
                tray_shows(&app, None, crate::panel::autostart().ok());
            });
        }
        "quit" => app.exit(0),
        _ => {}
    })
    .on_tray_icon_event(|tray, e| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e {
            let _ = wallpaper_open_app(tray.app_handle().clone());
        }
    })
    .build(app)?;
    Ok(())
}

/// The wallpaper's menu, and the tray, ask for the app itself: bring the main window up and to the front.
#[tauri::command]
pub fn wallpaper_open_app(app: AppHandle) -> Result<(), String> {
    use tauri::Manager;
    let Some(main) = app.get_webview_window("main") else { return Ok(()) };
    main.show().map_err(|e| e.to_string())?;
    main.unminimize().map_err(|e| e.to_string())?;
    main.set_focus().map_err(|e| e.to_string())
}

/// One satellite's published orbit: its name and the two lines of its element set.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Tle {
    pub name: String,
    pub l1: String,
    pub l2: String,
}

/// Space stations, the brightest satellites and the GPS satellites, from CelesTrak's public
/// catalogue. Nothing about this PC is sent. The first group must arrive; the others are added when they do.
const TLE_GROUPS: [&str; 3] = ["stations", "visual", "gps-ops"];
/// ".2": GPS was added, so orbits saved before it are fetched again.
const TLE_FILE: &str = "satellites.2.tle";
/// Orbits are fetched again once the saved ones are this old.
const TLE_FRESH: std::time::Duration = std::time::Duration::from_secs(24 * 3600);
/// Past this age a saved orbit puts a satellite visibly in the wrong place, so none are shown.
const TLE_STALE: std::time::Duration = std::time::Duration::from_secs(14 * 24 * 3600);
/// After a fetch, worked or not, the catalogue is left alone for this long.
const TLE_RETRY: std::time::Duration = std::time::Duration::from_secs(2 * 3600);
static TLE_TRIED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Element sets from CelesTrak's three-line text: a name, then lines starting "1 " and "2 ".
fn parse_tles(text: &str) -> Vec<Tle> {
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect();
    lines
        .windows(3)
        .filter(|w| w[1].starts_with("1 ") && w[2].starts_with("2 ") && !w[0].starts_with("1 ") && !w[0].starts_with("2 "))
        .map(|w| Tle { name: w[0].trim().to_string(), l1: w[1].to_string(), l2: w[2].to_string() })
        .collect()
}

/// The orbits the wallpaper's satellites follow: saved for a day, fetched again after that. When
/// the fetch fails the saved ones are used until they are too old to be right.
#[tauri::command]
pub async fn wallpaper_satellites(app: AppHandle) -> Result<Vec<Tle>, String> {
    let path = crate::app_dir(&app).join(TLE_FILE);
    let age = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
    // Claimed before the request goes out, so two askers at once send one request between them.
    let due = !age(&path).is_some_and(|a| a < TLE_FRESH) && {
        let mut tried = TLE_TRIED.lock().unwrap();
        let due = !tried.is_some_and(|at| at.elapsed() < TLE_RETRY);
        if due {
            *tried = Some(std::time::Instant::now());
        }
        due
    };
    if due {
        let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(10)).build().map_err(|e| e.to_string())?;
        let mut all = String::new();
        for group in TLE_GROUPS {
            let url = format!("https://celestrak.org/NORAD/elements/gp.php?GROUP={group}&FORMAT=tle");
            let text = match client.get(url).send().await {
                Ok(res) => res.text().await.unwrap_or_default(),
                Err(_) => String::new(),
            };
            if parse_tles(&text).is_empty() {
                if all.is_empty() {
                    break;
                }
                continue;
            }
            all.push_str(&text);
            all.push('\n');
        }
        if !all.is_empty() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(&path, all);
        }
    }
    if !age(&path).is_some_and(|a| a < TLE_STALE) {
        return Err("no current orbits".into());
    }
    Ok(parse_tles(&std::fs::read_to_string(&path).map_err(|e| e.to_string())?))
}

/// What the public catalogue says a satellite is: its kind, whose it is, and when and where it went up.
#[derive(Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct SatFact {
    /// Its catalogue number, as in its orbit's first line.
    pub id: u32,
    /// "PAY" (a satellite), "R/B" (a rocket stage), "DEB" (debris) or "UNK".
    pub kind: String,
    /// The catalogue's code for its owner, such as "US" or "PRC".
    pub owner: String,
    /// The launch date, year-month-day.
    pub launched: String,
    /// The catalogue's code for its launch site, such as "AFETR".
    pub site: String,
    /// The catalogue's status code: "+" working, "-" not, and a few rarer ones.
    pub status: String,
}

const CAT_FILE: &str = "satellites.cat.json";
/// What a satellite is does not change: the saved catalogue is good for a week.
const CAT_FRESH: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);
static CAT_TRIED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Catalogue records from CelesTrak's JSON. A record without a number is left out; any other
/// field that is missing is left empty.
fn parse_satcat(text: &str) -> Vec<SatFact> {
    let Ok(rows) = serde_json::from_str::<Vec<serde_json::Value>>(text) else { return Vec::new() };
    let field = |r: &serde_json::Value, k: &str| r.get(k).and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    rows.iter()
        .filter_map(|r| {
            let id = r.get("NORAD_CAT_ID").and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))?;
            Some(SatFact {
                id: u32::try_from(id).ok()?,
                kind: field(r, "OBJECT_TYPE"),
                owner: field(r, "OWNER"),
                launched: field(r, "LAUNCH_DATE"),
                site: field(r, "LAUNCH_SITE"),
                status: field(r, "OPS_STATUS_CODE"),
            })
        })
        .collect()
}

/// What each of the wallpaper's satellites is, from the same public catalogue as their orbits.
/// Saved for a week. Without it the satellites are still drawn; their cards just say less.
#[tauri::command]
pub async fn wallpaper_satcat(app: AppHandle) -> Vec<SatFact> {
    let path = crate::app_dir(&app).join(CAT_FILE);
    let fresh = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a < CAT_FRESH);
    let due = !fresh && {
        let mut tried = CAT_TRIED.lock().unwrap();
        let due = !tried.is_some_and(|at| at.elapsed() < TLE_RETRY);
        if due {
            *tried = Some(std::time::Instant::now());
        }
        due
    };
    if due {
        if let Ok(client) = reqwest::Client::builder().timeout(std::time::Duration::from_secs(10)).build() {
            let mut all = Vec::new();
            for group in TLE_GROUPS {
                let url = format!("https://celestrak.org/satcat/records.php?GROUP={group}&FORMAT=JSON");
                if let Ok(res) = client.get(url).send().await {
                    all.extend(parse_satcat(&res.text().await.unwrap_or_default()));
                }
            }
            if !all.is_empty() {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let _ = std::fs::write(&path, serde_json::to_string(&all).unwrap_or_default());
            }
        }
    }
    std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// A rocket launch from the public schedule (The Space Devs' Launch Library 2).
#[derive(Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Launch {
    /// The rocket, such as "Falcon 9 Block 5".
    pub rocket: String,
    /// Who flies it, such as "SpaceX".
    pub provider: String,
    pub mission: String,
    /// What the mission is for, in a sentence or two. Empty when the schedule doesn't say.
    pub about: String,
    /// Where it is going, such as "Low Earth Orbit".
    pub orbit: String,
    /// The schedule's status, such as "Go", "TBD" or "In Flight".
    pub status: String,
    /// When it lifts off (or did), as the schedule gives it: an ISO time in UTC.
    pub net: String,
    pub pad: String,
    pub place: String,
    pub lat: f64,
    pub lng: f64,
}

const LAUNCH_URL: &str = "https://ll.thespacedevs.com/2.2.0/launch/upcoming/?limit=12&mode=normal";
const LAUNCH_FILE: &str = "launches.json";
/// The schedule's free use allows a few requests an hour: one an hour at most, worked or not.
const LAUNCH_FRESH: std::time::Duration = std::time::Duration::from_secs(3600);
static LAUNCH_TRIED: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// Launches from the schedule's JSON. One without a pad position is left out.
fn parse_launches(text: &str) -> Vec<Launch> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(text) else { return Vec::new() };
    let s = |v: &serde_json::Value, path: &[&str]| -> String {
        let mut at = v;
        for k in path {
            at = match at.get(k) {
                Some(x) => x,
                None => return String::new(),
            };
        }
        // The schedule's text is sometimes UTF-8 read as Latin-1 once: put its apostrophes back.
        at.as_str().unwrap_or("").trim().replace("\u{e2}\u{20ac}\u{2122}", "\u{2019}")
    };
    let num = |v: Option<&serde_json::Value>| v.and_then(|x| x.as_f64().or_else(|| x.as_str()?.trim().parse().ok()));
    let first_sentences = |t: String| -> String {
        let t = t.split("\n").next().unwrap_or("").trim().to_string();
        if t.chars().count() <= 220 {
            return t;
        }
        let cut: String = t.chars().take(220).collect();
        match cut.rfind(". ") {
            Some(i) => cut[..=i].to_string(),
            None => format!("{}\u{2026}", cut.trim_end()),
        }
    };
    v.get("results")
        .and_then(|r| r.as_array())
        .map(|rows| {
            rows.iter()
                .filter_map(|r| {
                    let pad = r.get("pad")?;
                    let (lat, lng) = (num(pad.get("latitude"))?, num(pad.get("longitude"))?);
                    if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lng) {
                        return None;
                    }
                    Some(Launch {
                        rocket: s(r, &["rocket", "configuration", "full_name"]),
                        provider: s(r, &["launch_service_provider", "name"]),
                        mission: s(r, &["mission", "name"]),
                        about: first_sentences(s(r, &["mission", "description"])),
                        orbit: s(r, &["mission", "orbit", "name"]),
                        status: s(r, &["status", "abbrev"]),
                        net: s(r, &["net"]),
                        pad: s(pad, &["name"]),
                        place: s(pad, &["location", "name"]),
                        lat,
                        lng,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The next rocket launches, from the public schedule. Saved for an hour; when the schedule can't be
/// reached the saved list is used. Nothing about this PC is sent.
#[tauri::command]
pub async fn wallpaper_launches(app: AppHandle) -> Vec<Launch> {
    let path = crate::app_dir(&app).join(LAUNCH_FILE);
    let fresh = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|a| a < LAUNCH_FRESH);
    let due = !fresh && {
        let mut tried = LAUNCH_TRIED.lock().unwrap();
        let due = !tried.is_some_and(|at| at.elapsed() < LAUNCH_FRESH);
        if due {
            *tried = Some(std::time::Instant::now());
        }
        due
    };
    if due {
        if let Ok(client) = reqwest::Client::builder().timeout(std::time::Duration::from_secs(10)).build() {
            if let Ok(res) = client.get(LAUNCH_URL).send().await {
                let got = parse_launches(&res.text().await.unwrap_or_default());
                if !got.is_empty() {
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let _ = std::fs::write(&path, serde_json::to_string(&got).unwrap_or_default());
                }
            }
        }
    }
    std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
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

/// Whether the wallpaper can be seen on a monitor. Windows calls the empty desktop itself a
/// full-screen app ("busy") whenever it is in front, so with every window closed or minimised the
/// library reports the monitor hidden. With the desktop in front, "fullscreen" alone hides nothing.
fn seen(visible: bool, reasons: &[String], desktop_in_front: bool) -> bool {
    visible || (desktop_in_front && reasons.iter().all(|r| !matches!(r.as_str(), "covered" | "locked" | "displayOff")) && reasons.iter().any(|r| r == "fullscreen"))
}

/// The desktop itself (its icons, or the wallpaper behind them) is the window in front, or the
/// window in front is not on screen at all (after Win+D focus can land on this app's hidden window).
#[cfg(windows)]
fn desktop_in_front() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, IsIconic, IsWindowVisible};
    // SAFETY: the buffer is ours and its length is passed; a stale or null handle just gives 0.
    let (class, on_screen) = unsafe {
        let front = GetForegroundWindow();
        let mut buf = [0u16; 64];
        let n = GetClassNameW(front, buf.as_mut_ptr(), buf.len() as i32);
        (String::from_utf16_lossy(&buf[..n.max(0) as usize]), IsWindowVisible(front) != 0 && IsIconic(front) == 0)
    };
    matches!(class.as_str(), "Progman" | "WorkerW") || !on_screen
}

#[cfg(not(windows))]
fn desktop_in_front() -> bool {
    false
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
        state.home.store(false, Ordering::Relaxed);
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

    let desktop = desktop_in_front();
    let visible = app.wallpaper().visibility().map_err(|e| e.to_string())?.iter().any(|m| m.window_labels.contains(&label) && seen(m.visible, &m.reasons, desktop));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_from_the_first_start_but_never_turned_back_on() {
        let dir = std::env::temp_dir().join(format!("rig-doctor-wallpaper-{}", std::process::id()));
        let fresh = || {
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
        };
        let is_on = || dir.join(FLAG).exists();
        fresh();
        assert!(settle(&dir) && is_on(), "a new install");
        assert!(!settle(&dir) && is_on(), "only the first start is the first");
        write(&dir, false).unwrap();
        assert!(!settle(&dir) && !is_on(), "turned off stays off");
        fresh();
        std::fs::write(dir.join("config.json"), "{}").unwrap();
        assert!(!settle(&dir) && !is_on(), "used before without it");
        fresh();
        std::fs::write(dir.join("config.json"), "{}").unwrap();
        std::fs::write(dir.join(FLAG), "").unwrap();
        assert!(!settle(&dir) && is_on(), "used before with it");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn the_window_stays_closed_only_when_there_is_an_icon_to_open_it_from() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(starts_closed(true, false, &a(&["app"])));
        assert!(!starts_closed(true, true, &a(&["app"])), "the very first start");
        assert!(!starts_closed(false, false, &a(&["app"])), "no icon to open it from");
        assert!(starts_closed(false, false, &a(&["app", "--background"])));
        assert!(!starts_closed(true, false, &a(&["app", "--window"])));
    }

    #[test]
    fn the_empty_desktop_in_front_is_not_a_fullscreen_app() {
        let r = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(seen(true, &[], false));
        assert!(seen(false, &r(&["fullscreen"]), true), "desktop in front: Windows' 'busy' is the desktop itself");
        assert!(!seen(false, &r(&["fullscreen"]), false), "a real full-screen app still hides it");
        assert!(!seen(false, &r(&["fullscreen", "locked"]), true));
        assert!(!seen(false, &r(&["covered"]), true));
        assert!(!seen(false, &r(&["fullscreen", "displayOff"]), true));
    }

    #[test]
    fn parse_launches_reads_pads_as_text_or_numbers_and_skips_unplaced() {
        let text = r#"{"results":[
          {"net":"2026-12-21T21:13:57Z","status":{"abbrev":"Go"},"launch_service_provider":{"name":"SpaceX"},
           "rocket":{"configuration":{"full_name":"Falcon 9 Block 5"}},
           "mission":{"name":"Demo","description":"It goes up.\r\n\r\nMore later.","orbit":{"name":"Low Earth Orbit"}},
           "pad":{"name":"SLC-40","latitude":"28.56","longitude":"-80.57","location":{"name":"Cape Canaveral, FL, USA"}}},
          {"net":"x","pad":{"name":"Nowhere"}},
          {"net":"y","mission":{"description":"The booster\u00e2\u20ac\u2122s job."},"pad":{"latitude":62.9,"longitude":40.5}}
        ]}"#;
        let got = parse_launches(text);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].rocket, "Falcon 9 Block 5");
        assert_eq!(got[0].about, "It goes up.");
        assert_eq!((got[0].lat, got[0].lng), (28.56, -80.57));
        assert_eq!(got[0].place, "Cape Canaveral, FL, USA");
        assert_eq!(got[1].about, "The booster\u{2019}s job.");
        assert_eq!(got[1].rocket, "");
        assert!(parse_launches("not json").is_empty());
    }

    #[test]
    fn parse_satcat_reads_records_and_skips_junk() {
        let text = r#"[{"OBJECT_NAME":"ISS (ZARYA)","NORAD_CAT_ID":25544,"OBJECT_TYPE":"PAY","OPS_STATUS_CODE":"+","OWNER":"ISS","LAUNCH_DATE":"1998-11-20","LAUNCH_SITE":"TTMTR"},
            {"NORAD_CAT_ID":"12139","OBJECT_TYPE":"R/B","OWNER":"CIS"},{"OBJECT_NAME":"no number"}]"#;
        let got = parse_satcat(text);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], SatFact { id: 25544, kind: "PAY".into(), owner: "ISS".into(), launched: "1998-11-20".into(), site: "TTMTR".into(), status: "+".into() });
        assert_eq!((got[1].id, got[1].kind.as_str(), got[1].launched.as_str()), (12139, "R/B", ""));
        assert!(parse_satcat("<html>Service Unavailable</html>").is_empty());
    }

    #[test]
    fn parse_tles_reads_names_and_both_lines_and_skips_junk() {
        let text = "ISS (ZARYA)             \n1 25544U 98067A   26354.50000000  .00010000  00000+0  18000-3 0  9990\n2 25544  51.6400 100.0000 0005000  90.0000 270.0000 15.50000000    10\n<html>not an orbit</html>\nCSS (TIANHE)\n1 48274U 21035A   26354.50000000  .00020000  00000+0  25000-3 0  9990\n2 48274  41.4700 200.0000 0006000  80.0000 280.0000 15.60000000    10\n";
        let got = parse_tles(text);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].name, "ISS (ZARYA)");
        assert!(got[0].l1.starts_with("1 25544U") && got[0].l2.starts_with("2 25544"));
        assert_eq!(got[1].name, "CSS (TIANHE)");
        assert!(parse_tles("<html>blocked</html>").is_empty());
    }
}
