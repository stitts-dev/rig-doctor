//! What is at this PC, for the home view: the Claude sessions running here and the devices on its
//! network. The page gets names, a number for each device, and at most the last part of an address.
//! No full address of any kind is returned, logged or sent anywhere. The list is what the system
//! already knows; the network is looked through only when Find devices is pressed (scan.rs).

use crate::devices::{Kind, Store};
use crate::scan::{self, Heard};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};

/// A session whose turn ended longer ago than this is no longer "waiting": it was likely left open.
const WAITING_MS: u64 = 12 * 3_600_000;
/// How much of a transcript's end is read for a session's last line.
const TAIL_BYTES: u64 = 64 * 1024;
const SAID_MAX: usize = 110;
/// Seconds between 1601 (where Windows counts a process's start from) and 1970.
const FILETIME_TO_UNIX: u64 = 11_644_473_600;

#[derive(Serialize, Debug, PartialEq)]
pub struct Agent {
    pub name: String,
    pub project: String,
    /// "waiting" (its turn ended, it is on you), "working", or "idle" (waiting since long ago).
    pub state: &'static str,
    /// The last line it said, for a waiting session. Empty when it can't be read.
    pub said: String,
    /// When it last changed state, in Unix milliseconds. For the deck (src/deck.rs), not the page.
    #[serde(skip)]
    pub since: u64,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct Device {
    /// This app's own number for it. 0 is this PC.
    pub id: u32,
    pub name: String,
    #[serde(rename = "self")]
    pub is_self: bool,
    pub router: bool,
    /// Whether `name` is a real name, not "Unknown device".
    pub named: bool,
    /// What it was said to be when it was named.
    pub kind: Option<Kind>,
    /// What it looks like from what it answered. A guess, and shown as one.
    pub hint: Option<Kind>,
    /// The open standard it says it speaks: "Matter" or "HomeKit".
    pub speaks: Option<&'static str>,
    /// The last part of its address, for a device with no name.
    pub ends: Option<u8>,
}

/// One row of the system's neighbour table.
pub struct Neighbour {
    pub ip: Ipv4Addr,
    pub mac: [u8; 6],
    /// Seen lately (reachable, stale, delay or probe), not a fixed or failed entry.
    pub reachable: bool,
}

/// When the session's process started, in Unix seconds. The file keeps it as Windows writes it.
fn proc_start(session: &Value) -> Option<u64> {
    let ticks: u64 = session.get("procStart")?.as_str()?.parse().ok()?;
    (ticks / 10_000_000).checked_sub(FILETIME_TO_UNIX)
}

/// A session file as an agent, or None when it is not a live session: a field is missing, its
/// process is gone, or the process number now belongs to something started at another time.
pub fn agent_from(session: &Value, running_since: Option<u64>, now_ms: u64, tail: &str) -> Option<Agent> {
    let started = proc_start(session)?;
    if running_since?.abs_diff(started) > 2 {
        return None;
    }
    let status = session.get("status")?.as_str()?;
    let changed = session.get("statusUpdatedAt")?.as_u64()?;
    let cwd = session.get("cwd")?.as_str()?;
    let project = cwd.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("").to_string();
    let name = session.get("name").and_then(Value::as_str).unwrap_or("").trim();
    let state = match status {
        "busy" => "working",
        "idle" if now_ms.saturating_sub(changed) <= WAITING_MS => "waiting",
        "idle" => "idle",
        _ => return None,
    };
    Some(Agent {
        name: if name.is_empty() { project.clone() } else { name.to_string() },
        project,
        state,
        said: if state == "waiting" { last_said(tail) } else { String::new() },
        since: changed,
    })
}

/// The last line of the last thing the assistant said in a transcript's tail, without markdown marks.
pub fn last_said(tail: &str) -> String {
    for line in tail.lines().rev() {
        let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
        if entry.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(parts) = entry.pointer("/message/content").and_then(Value::as_array) else { continue };
        let text = parts.iter().rev().find_map(|p| (p.get("type")?.as_str()? == "text").then(|| p.get("text")?.as_str()).flatten());
        let Some(last) = text.and_then(|t| t.lines().rev().find(|l| !l.trim().is_empty())) else { continue };
        let plain: String = last.trim().trim_start_matches("- ").chars().filter(|c| !matches!(c, '*' | '`')).collect();
        return plain.chars().take(SAID_MAX).collect();
    }
    String::new()
}

/// The last `max` bytes of a file as text. Empty when it can't be read.
pub fn read_tail(path: &Path, max: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if f.seek(SeekFrom::Start(len.saturating_sub(max))).is_err() {
        return String::new();
    }
    let mut bytes = Vec::new();
    if f.take(max).read_to_end(&mut bytes).is_err() {
        return String::new();
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The Claude sessions running on this PC, from the files Claude keeps about them. With `said`
/// off, no transcript is opened at all.
#[tauri::command]
pub async fn home_agents(window: WebviewWindow, said: bool) -> Result<Vec<Agent>, String> {
    may(window.label())?;
    tauri::async_runtime::spawn_blocking(move || agents(said)).await.map_err(|e| e.to_string())
}

pub(crate) fn agents(said: bool) -> Vec<Agent> {
    let Some(claude) = dirs::home_dir().map(|h| h.join(".claude")) else { return Vec::new() };
    let Ok(files) = std::fs::read_dir(claude.join("sessions")) else { return Vec::new() };
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let projects: Vec<_> = std::fs::read_dir(claude.join("projects")).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    let mut out = Vec::new();
    for file in files.flatten() {
        let Ok(text) = std::fs::read_to_string(file.path()) else { continue };
        let Ok(session) = serde_json::from_str::<Value>(&text) else { continue };
        let Some(pid) = session.get("pid").and_then(Value::as_u64) else { continue };
        let running = sys.process(sysinfo::Pid::from_u32(pid as u32)).map(|p| p.start_time());
        // The transcript is read only for a session that is waiting: its last line is all that is shown.
        let waiting = said && agent_from(&session, running, now_ms, "").is_some_and(|a| a.state == "waiting");
        let tail = match (waiting, session.get("sessionId").and_then(Value::as_str)) {
            (true, Some(id)) if id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => projects
                .iter()
                .map(|p| p.join(format!("{id}.jsonl")))
                .find(|p| p.is_file())
                .map(|p| read_tail(&p, TAIL_BYTES))
                .unwrap_or_default(),
            _ => String::new(),
        };
        if let Some(a) = agent_from(&session, running, now_ms, &tail) {
            out.push(a);
        }
    }
    out
}

/// This PC, then what the neighbour table holds. A name given here wins over the network's own.
pub fn devices_from(me: &str, gateway: Option<Ipv4Addr>, rows: &[Neighbour], store: &mut Store, heard: &HashMap<[u8; 6], Heard>, name_of: &dyn Fn(Ipv4Addr) -> Option<String>) -> Vec<Device> {
    let mut out = vec![Device { id: 0, name: me.to_string(), is_self: true, router: false, named: true, kind: None, hint: None, speaks: None, ends: None }];
    for r in rows.iter().filter(|r| is_device(r)) {
        let id = store.id_of(r.mac);
        let given = store.given(id);
        let router = Some(r.ip) == gateway;
        let known = given.map(|d| d.name.clone()).or_else(|| {
            if router {
                return Some("Router".into());
            }
            name_of(r.ip).map(|n| n.split('.').next().unwrap_or("").to_string()).filter(|n| !n.is_empty() && !holds_address(n, r))
        });
        let heard = heard.get(&r.mac);
        out.push(Device {
            id,
            is_self: false,
            router,
            named: known.is_some(),
            kind: given.map(|d| d.kind),
            hint: heard.and_then(scan::hint),
            speaks: heard.and_then(scan::speaks),
            ends: known.is_none().then(|| r.ip.octets()[3]),
            name: known.unwrap_or_else(|| "Unknown device".into()),
        });
    }
    out
}

/// Some routers name a device after its own address, which must not reach the page.
fn holds_address(name: &str, r: &Neighbour) -> bool {
    let plain: String = name.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_lowercase();
    let mac: String = r.mac.iter().map(|b| format!("{b:02x}")).collect();
    let ip = r.ip.octets();
    plain.contains(&mac) || plain.contains(&ip.map(|o| o.to_string()).concat()) || plain.contains(&ip.map(|o| format!("{o:03}")).concat())
}

/// Not: entries not seen lately, and group and broadcast addresses, which are not devices.
fn is_device(r: &Neighbour) -> bool {
    r.reachable && r.mac[0] & 1 == 0 && r.mac != [0; 6]
}

/// The names given to devices, and what they answered to the last look.
#[derive(Default)]
struct Known {
    store: Option<Store>,
    heard: HashMap<[u8; 6], Heard>,
}

static KNOWN: Mutex<Option<Known>> = Mutex::new(None);
/// The device the naming box is open for.
static NAMING: Mutex<Option<u32>> = Mutex::new(None);
static LOOKING: AtomicBool = AtomicBool::new(false);
/// The page hears this when a name was given in the naming box.
const CHANGED: &str = "home-changed";
const NAMING_WINDOW: &str = "naming";

/// Runs `f` with what is known, read from the file the first time.
fn with_known<T>(app: &AppHandle, f: impl FnOnce(&mut Store, &mut HashMap<[u8; 6], Heard>) -> T) -> Result<T, String> {
    let mut all: MutexGuard<Option<Known>> = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let k = all.get_or_insert_with(Default::default);
    if k.store.is_none() {
        k.store = Some(crate::devices::load(&crate::app_dir(app)).map_err(|e| format!("The saved names can't be read just now: {e}"))?);
    }
    Ok(f(k.store.get_or_insert_default(), &mut k.heard))
}

/// Only the windows that show the home view may change it or look round the network.
pub(crate) fn may(label: &str) -> Result<(), String> {
    if label == "main" || label == NAMING_WINDOW || label.starts_with("wallpaper-") {
        Ok(())
    } else {
        Err("Not from this window.".into())
    }
}

/// What this build has beyond the usual, so a page knows what to show. "cameras" only in a build
/// with `unofficial-home`.
#[tauri::command]
pub fn home_extras() -> Vec<&'static str> {
    if cfg!(feature = "unofficial-home") {
        vec!["cameras"]
    } else {
        Vec::new()
    }
}

/// The devices this PC has lately seen on its network.
#[tauri::command]
pub async fn home_devices(app: AppHandle, window: WebviewWindow) -> Result<Vec<Device>, String> {
    may(window.label())?;
    tauri::async_runtime::spawn_blocking(move || devices(&app)).await.map_err(|e| e.to_string())?
}

/// Gives a device a name and says what it is.
#[tauri::command]
pub fn home_name(app: AppHandle, window: WebviewWindow, id: u32, name: String, kind: Kind) -> Result<(), String> {
    may(window.label())?;
    with_known(&app, |store, _| {
        let before = store.clone();
        store.rename(id, &name, kind)?;
        crate::devices::save(&crate::app_dir(&app), store).inspect_err(|_| *store = before)
    })??;
    count_again();
    let _ = app.emit(CHANGED, ());
    if window.label() == NAMING_WINDOW {
        let _ = window.close();
    }
    Ok(())
}

/// What is known of a device, for the naming box to start from.
#[derive(Serialize)]
pub struct Naming {
    pub id: u32,
    /// The name it has now, from here or from the network. Empty when it has none.
    pub name: String,
    /// What it was said to be, or else what it looks like.
    pub kind: Option<Kind>,
    /// The last part of its address, for a device with no name.
    pub ends: Option<u8>,
}

fn naming_of(id: u32, given: Option<&crate::devices::Known>, seen: Option<&Device>) -> Naming {
    Naming {
        id,
        name: given.map(|d| d.name.clone()).or_else(|| seen.filter(|d| d.named).map(|d| d.name.clone())).unwrap_or_default(),
        kind: given.map(|d| d.kind).or_else(|| seen.and_then(|d| d.hint)),
        ends: seen.and_then(|d| d.ends),
    }
}

/// How big the naming box is at Windows' own text size.
const NAMING_SIZE: (f64, f64) = (380.0, 214.0);

/// The naming box's size for a page drawn at `dpr` on a display of this `scale`. Windows' text size
/// enlarges the page but not its window, which would cut off the buttons.
fn naming_size(dpr: f64, scale: f64) -> (f64, f64) {
    let text = if dpr > 0.0 && scale > 0.0 { (dpr / scale).max(1.0) } else { 1.0 };
    (NAMING_SIZE.0 * text, NAMING_SIZE.1 * text)
}

/// The naming box reports the scale it was drawn at, and its window grows to fit.
#[tauri::command]
pub fn home_naming_fit(window: WebviewWindow, dpr: f64) -> Result<(), String> {
    if window.label() != NAMING_WINDOW {
        return Err("Not from this window.".into());
    }
    let (w, h) = naming_size(dpr, window.scale_factor().map_err(|e| e.to_string())?);
    if (w, h) == NAMING_SIZE {
        return Ok(());
    }
    window.set_size(tauri::LogicalSize::new(w, h)).map_err(|e| e.to_string())?;
    window.center().map_err(|e| e.to_string())
}

/// Opens the naming box: a small window of its own, because the wallpaper is never sent the keyboard.
#[tauri::command]
pub async fn home_name_box(app: AppHandle, window: WebviewWindow, id: u32) -> Result<(), String> {
    may(window.label())?;
    *NAMING.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
    if let Some(open) = app.get_webview_window(NAMING_WINDOW) {
        let _ = app.emit_to(NAMING_WINDOW, "naming-for", ());
        return open.set_focus().map_err(|e| e.to_string());
    }
    tauri::WebviewWindowBuilder::new(&app, NAMING_WINDOW, tauri::WebviewUrl::App("naming.html".into()))
        .title("Name this device")
        .inner_size(NAMING_SIZE.0, NAMING_SIZE.1)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .center()
        .background_color(tauri::webview::Color(0, 0, 0, 255))
        .build()
        .map(drop)
        .map_err(|e| e.to_string())
}

/// Which device the naming box is for.
#[tauri::command]
pub async fn home_naming(app: AppHandle, window: WebviewWindow) -> Result<Option<Naming>, String> {
    may(window.label())?;
    let Some(id) = *NAMING.lock().unwrap_or_else(|e| e.into_inner()) else { return Ok(None) };
    tauri::async_runtime::spawn_blocking(move || {
        // A device that has left the network since can still be renamed.
        let seen = devices(&app).unwrap_or_default();
        with_known(&app, |store, _| Some(naming_of(id, store.given(id), seen.iter().find(|d| d.id == id))))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn home_naming_close(window: WebviewWindow) {
    if window.label() == NAMING_WINDOW {
        let _ = window.close();
    }
}

/// Home at a glance, for the mini screen. Names of sessions and counts, never what was said: the
/// small screen is in view of anyone at the desk.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Glance {
    /// The sessions waiting, the newest first, and how many there wasn't room for.
    pub waiting: Vec<String>,
    pub more: usize,
    /// When the newest of them began to wait, in Unix milliseconds.
    pub since: Option<u64>,
    pub working: usize,
    pub devices: usize,
    pub unnamed: usize,
    /// Find devices is looking.
    pub looking: bool,
}

const GLANCE_NAMES: usize = 4;
/// Reading the sessions lists every process, so the mini screen and the deck share one look.
const AGENTS_EVERY: Duration = Duration::from_secs(5);
const DEVICES_EVERY: Duration = Duration::from_secs(60);
static RECENT: Mutex<Option<(Instant, Vec<Agent>)>> = Mutex::new(None);
/// How many devices there are, and how many have no name. Empty when it has to be counted again.
static COUNTED: Mutex<Option<(Instant, usize, usize)>> = Mutex::new(None);

/// What `f` does with the sessions, read again only when the last look is old. Without what they said.
pub(crate) fn recent<T>(f: impl FnOnce(&[Agent]) -> T) -> T {
    let mut slot = RECENT.lock().unwrap_or_else(|e| e.into_inner());
    if slot.as_ref().is_none_or(|(at, _)| at.elapsed() >= AGENTS_EVERY) {
        *slot = Some((Instant::now(), agents(false)));
    }
    f(slot.as_ref().map_or(&[], |(_, a)| a))
}

fn count_again() {
    *COUNTED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn glance_of(agents: &[Agent], devices: usize, unnamed: usize, looking: bool) -> Glance {
    let mut waiting: Vec<&Agent> = agents.iter().filter(|a| a.state == "waiting").collect();
    waiting.sort_by_key(|a| std::cmp::Reverse(a.since));
    Glance {
        since: waiting.first().map(|a| a.since),
        more: waiting.len().saturating_sub(GLANCE_NAMES),
        waiting: waiting.iter().take(GLANCE_NAMES).map(|a| a.name.clone()).collect(),
        working: agents.iter().filter(|a| a.state == "working").count(),
        devices,
        unnamed,
        looking,
    }
}

/// Blocking: it reads the process list and the neighbour table when the last look is old.
pub fn glance(app: &AppHandle) -> Glance {
    let mut slot = COUNTED.lock().unwrap_or_else(|e| e.into_inner());
    if slot.is_none_or(|(at, ..)| at.elapsed() >= DEVICES_EVERY) {
        if let Ok(all) = devices(app) {
            *slot = Some((Instant::now(), all.len(), all.iter().filter(|d| !d.named).count()));
        }
    }
    let (devices, unnamed) = slot.map_or((0, 0), |(_, all, unnamed)| (all, unnamed));
    drop(slot);
    recent(|a| glance_of(a, devices, unnamed, LOOKING.load(Ordering::Relaxed)))
}

/// Brings up the Claude app, where the waiting sessions are.
#[tauri::command]
pub fn home_open_claude(window: WebviewWindow) -> Result<(), String> {
    may(window.label())?;
    crate::deck::open_claude().map(drop)
}

/// What a look round the network came to.
#[derive(Serialize, Debug, Default, PartialEq)]
pub struct Found {
    /// Nothing was looked at: this network hasn't been said to be home yet.
    pub ask: bool,
    /// Devices that were not on the list before.
    pub new: usize,
    /// A game started, so it ended early.
    pub cut_short: bool,
}

/// Find devices: looks round the home network once. Never during a game, never twice at once, and on
/// a network not looked at before only once it was said to be home (`is_home`).
#[tauri::command]
pub async fn home_scan(app: AppHandle, window: WebviewWindow, is_home: bool) -> Result<Found, String> {
    may(window.label())?;
    tauri::async_runtime::spawn_blocking(move || find(&app, is_home)).await.map_err(|e| e.to_string())?
}

/// Lets the next look start, however this one ended.
struct Looking;
impl Drop for Looking {
    fn drop(&mut self) {
        LOOKING.store(false, Ordering::Release);
    }
}

fn find(app: &AppHandle, is_home: bool) -> Result<Found, String> {
    // The list comes from Windows' own neighbour table: elsewhere there is nothing to add to.
    if !cfg!(windows) {
        return Err("Finding devices works on Windows only for now.".into());
    }
    let dir = crate::app_dir(app);
    scan::allowed(crate::update::game_now(&dir).as_deref(), false)?;
    scan::allowed(None, LOOKING.swap(true, Ordering::AcqRel))?;
    let _looking = Looking;
    let (me, prefix) = scan::here().ok_or("This PC isn't connected to a network.")?;
    let targets = scan::targets(me, prefix)?;
    // Without a router of its own this is a VPN's tunnel, not a home.
    let (gateway, seen) = neighbours().ok_or("This PC isn't connected to a network.")?;
    let router = seen.iter().find(|r| Some(r.ip) == gateway && r.mac != [0; 6]).map(|r| r.mac).ok_or("No home router found. If a VPN is on, turn it off and try again.")?;
    if with_known(app, |store, _| store.home)? != Some(router) {
        if !is_home {
            return Ok(Found { ask: true, ..Default::default() });
        }
        with_known(app, |store, _| {
            store.home = Some(router);
            crate::devices::save(&dir, store)
        })??;
    }
    let rows = || -> Vec<Neighbour> {
        neighbours().map(|(_, r)| r).unwrap_or_default().into_iter().filter(is_device).collect()
    };
    let before: HashSet<[u8; 6]> = rows().iter().map(|r| r.mac).collect();
    let cut_short = AtomicBool::new(false);
    let answers = scan::look(me, &targets, || {
        let game = crate::update::game_now(&dir).is_some();
        cut_short.fetch_or(game, Ordering::Relaxed);
        game
    });
    // An answer is kept under the device's hardware address: its network address can move.
    let after = rows();
    with_known(app, |_, heard| heard.extend(after.iter().filter_map(|r| answers.get(&r.ip).map(|h| (r.mac, h.clone())))))?;
    count_again();
    let new = after.iter().map(|r| r.mac).collect::<HashSet<_>>().difference(&before).count();
    Ok(Found { ask: false, new, cut_short: cut_short.into_inner() })
}

#[cfg(not(windows))]
fn neighbours() -> Option<(Option<Ipv4Addr>, Vec<Neighbour>)> {
    None
}

#[cfg(windows)]
use win::neighbours;

#[cfg(not(windows))]
fn devices(_: &AppHandle) -> Result<Vec<Device>, String> {
    Ok(Vec::new())
}

#[cfg(windows)]
fn devices(app: &AppHandle) -> Result<Vec<Device>, String> {
    let me = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".into());
    // No way out (offline): this PC alone.
    let (gateway, rows) = neighbours().unwrap_or_default();
    let keys: Vec<names::Key> = rows.iter().filter(|r| r.reachable && Some(r.ip) != gateway).map(|r| (r.ip, r.mac)).collect();
    names::look_up(&keys);
    with_known(app, |store, heard| devices_from(&me, gateway, &rows, store, heard, &|ip| keys.iter().find(|k| k.0 == ip).and_then(names::of)))
}

/// Device names by reverse lookup. Each device is asked about once for the life of the app, all
/// of a reading's at once; a name that comes in late is there for the next reading. A device is
/// its address and hardware address together, so an address handed to another device is asked again.
#[cfg(windows)]
mod names {
    use std::collections::HashMap;
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};

    pub type Key = (Ipv4Addr, [u8; 6]);
    /// How long one reading waits for names still being looked up.
    const WAIT: Duration = Duration::from_millis(300);
    /// None while its lookup is running; then the name, or None inside for no name.
    static KNOWN: OnceLock<Mutex<HashMap<Key, Option<Option<String>>>>> = OnceLock::new();

    fn known() -> std::sync::MutexGuard<'static, HashMap<Key, Option<Option<String>>>> {
        KNOWN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Starts a lookup for each device not asked about yet, then waits a moment for them.
    pub fn look_up(keys: &[Key]) {
        for &key in keys {
            if known().contains_key(&key) {
                continue;
            }
            known().insert(key, None);
            std::thread::spawn(move || {
                // A lookup that hands the address back as text has found no name.
                let name = dns_lookup::lookup_addr(&IpAddr::V4(key.0)).ok().filter(|n| n.parse::<IpAddr>().is_err());
                known().insert(key, Some(name));
            });
        }
        let until = Instant::now() + WAIT;
        while Instant::now() < until && keys.iter().any(|k| matches!(known().get(k), Some(None))) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn of(key: &Key) -> Option<String> {
        known().get(key).cloned().flatten().flatten()
    }
}

#[cfg(windows)]
mod win {
    use super::Neighbour;
    use std::net::Ipv4Addr;
    use windows_sys::Win32::NetworkManagement::IpHelper::{FreeMibTable, GetBestRoute2, GetIpNetTable2, MIB_IPFORWARD_ROW2, MIB_IPNET_ROW2, MIB_IPNET_TABLE2};
    use windows_sys::Win32::Networking::WinSock::{AF_INET, SOCKADDR_INET};

    fn v4(a: &SOCKADDR_INET) -> Option<Ipv4Addr> {
        // SAFETY: the family says which member of the union was written.
        unsafe { (a.si_family == AF_INET).then(|| Ipv4Addr::from(a.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes())) }
    }

    /// The default route's next hop, and the neighbour table of the adapter it leaves by.
    /// None when there is no route out (offline).
    pub fn neighbours() -> Option<(Option<Ipv4Addr>, Vec<Neighbour>)> {
        // SAFETY: every struct is zeroed plain data the calls fill in; the table the system
        // allocates is read within its stated length and freed before returning.
        unsafe {
            // Asking which way a public address would go touches nothing on the network.
            let mut dest: SOCKADDR_INET = std::mem::zeroed();
            dest.Ipv4.sin_family = AF_INET;
            dest.Ipv4.sin_addr.S_un.S_addr = u32::from_ne_bytes([1, 1, 1, 1]);
            let mut route: MIB_IPFORWARD_ROW2 = std::mem::zeroed();
            let mut from: SOCKADDR_INET = std::mem::zeroed();
            if GetBestRoute2(std::ptr::null(), 0, std::ptr::null(), &dest, 0, &mut route, &mut from) != 0 {
                return None;
            }
            let gateway = v4(&route.NextHop).filter(|g| !g.is_unspecified());
            let mut table: *mut MIB_IPNET_TABLE2 = std::ptr::null_mut();
            if GetIpNetTable2(AF_INET, &mut table) != 0 || table.is_null() {
                return Some((gateway, Vec::new()));
            }
            let rows = std::slice::from_raw_parts(std::ptr::addr_of!((*table).Table) as *const MIB_IPNET_ROW2, (*table).NumEntries as usize);
            let out = rows
                .iter()
                .filter(|r| r.InterfaceIndex == route.InterfaceIndex && r.PhysicalAddressLength == 6)
                .filter_map(|r| {
                    let mut mac = [0u8; 6];
                    mac.copy_from_slice(&r.PhysicalAddress[..6]);
                    // 2 probe, 3 delay, 4 stale, 5 reachable. Fixed entries (6) are group addresses.
                    Some(Neighbour { ip: v4(&r.Address)?, mac, reachable: (2..=5).contains(&r.State) })
                })
                .collect();
            FreeMibTable(table as *const _);
            Some((gateway, out))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 100 * 3_600_000;

    /// A session whose process started at Unix second 5000.
    fn s(status: &str, updated: u64) -> Value {
        serde_json::json!({"pid": 10, "procStart": "116444786000000000", "sessionId": "abc", "cwd": "C:\\work\\sample-app",
            "name": "Docs pass", "status": status, "statusUpdatedAt": updated})
    }

    #[test]
    fn the_naming_box_grows_with_windows_text_size() {
        assert_eq!(naming_size(1.5, 1.5), (380.0, 214.0));
        let (w, h) = naming_size(1.8, 1.5);
        assert!((w - 456.0).abs() < 0.01 && (h - 256.8).abs() < 0.01, "{w} x {h}");
        assert_eq!(naming_size(0.0, 1.5), (380.0, 214.0), "nonsense changes nothing");
        assert_eq!(naming_size(1.5, 0.0), (380.0, 214.0));
    }

    #[test]
    fn busy_is_working() {
        assert_eq!(agent_from(&s("busy", NOW), Some(5000), NOW, "").unwrap().state, "working");
    }

    #[test]
    fn idle_is_waiting() {
        assert_eq!(agent_from(&s("idle", NOW - 3_600_000), Some(5000), NOW, "").unwrap().state, "waiting");
    }

    #[test]
    fn idle_over_12h_is_idle() {
        assert_eq!(agent_from(&s("idle", NOW - 13 * 3_600_000), Some(5000), NOW, "").unwrap().state, "idle");
    }

    #[test]
    fn dead_process_is_dropped() {
        assert!(agent_from(&s("idle", NOW), None, NOW, "").is_none());
    }

    #[test]
    fn reused_pid_is_dropped() {
        assert!(agent_from(&s("idle", NOW), Some(9_999_000), NOW, "").is_none());
    }

    #[test]
    fn missing_or_odd_field_is_dropped() {
        assert!(agent_from(&serde_json::json!({"pid": 10}), Some(5000), NOW, "").is_none());
        assert!(agent_from(&s("paused", NOW), Some(5000), NOW, "").is_none());
        let mut v = s("idle", NOW);
        v["procStart"] = serde_json::json!(5000);
        assert!(agent_from(&v, Some(5000), NOW, "").is_none());
    }

    #[test]
    fn nameless_uses_folder() {
        let mut v = s("idle", NOW);
        v["name"] = serde_json::json!("");
        let a = agent_from(&v, Some(5000), NOW, "").unwrap();
        assert_eq!((a.name.as_str(), a.project.as_str()), ("sample-app", "sample-app"));
    }

    fn said(text: &str) -> String {
        serde_json::json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}).to_string()
    }

    #[test]
    fn said_is_last_text_line_stripped() {
        let tail = format!("{}\n{}\n", said("Done.\n**Want me to `push` it?**\n"), r#"{"type":"assistant","message":{"content":[{"type":"tool_use"}]}}"#);
        assert_eq!(last_said(&tail), "Want me to push it?");
    }

    #[test]
    fn said_only_for_waiting() {
        let tail = said("Still going");
        assert_eq!(agent_from(&s("idle", NOW), Some(5000), NOW, &tail).unwrap().said, "Still going");
        assert_eq!(agent_from(&s("busy", NOW), Some(5000), NOW, &tail).unwrap().said, "");
    }

    #[test]
    fn said_is_cut_to_110() {
        assert_eq!(last_said(&said(&"x".repeat(300))).chars().count(), 110);
    }

    #[test]
    fn said_skips_broken_first_line() {
        assert_eq!(last_said("xt\":\"cut\"}]}}\n"), "");
        assert_eq!(last_said(&format!("xt\":\"cut\"}}]}}\n{}\n", said("Whole"))), "Whole");
    }

    #[test]
    fn tail_reads_only_the_end() {
        let path = std::env::temp_dir().join(format!("rig-doctor-tail-{}.txt", std::process::id()));
        std::fs::write(&path, format!("{}END\n", "a".repeat(200_000))).unwrap();
        let tail = read_tail(&path, 65_536);
        std::fs::remove_file(&path).ok();
        assert!(tail.len() <= 65_536 && tail.ends_with("END\n"));
        assert_eq!(read_tail(Path::new("no-such-file"), 10), "");
    }

    fn n(last: u8, mac0: u8, ok: bool) -> Neighbour {
        Neighbour { ip: Ipv4Addr::new(192, 0, 2, last), mac: [mac0, 0, 0x5e, 1, 2, 3], reachable: ok }
    }

    fn list(me: &str, gateway: Option<Ipv4Addr>, rows: &[Neighbour], name_of: &dyn Fn(Ipv4Addr) -> Option<String>) -> Vec<Device> {
        devices_from(me, gateway, rows, &mut Store::default(), &HashMap::new(), name_of)
    }

    #[test]
    fn a_given_name_wins_over_the_networks() {
        let (mut store, rows) = (Store::default(), [n(7, 2, true)]);
        let id = store.id_of(rows[0].mac);
        let network = |_: Ipv4Addr| Some("sample-cam.lan".to_string());
        assert_eq!(devices_from("PC", None, &rows, &mut store, &HashMap::new(), &network)[1].name, "sample-cam");
        store.rename(id, "Porch", Kind::Camera).unwrap();
        let d = devices_from("PC", None, &rows, &mut store, &HashMap::new(), &network);
        assert_eq!((d[1].id, d[1].name.as_str(), d[1].kind, d[1].ends), (id, "Porch", Some(Kind::Camera), None));
    }

    #[test]
    fn a_name_made_of_its_address_is_no_name() {
        for name in ["192-0-2-7", "dhcp-192-000-002-007", "cam-02005e010203", "02-00-5E-01-02-03"] {
            let d = list("PC", None, &[n(7, 2, true)], &|_| Some(name.into()));
            assert_eq!((d[1].name.as_str(), d[1].named), ("Unknown device", false), "{name}");
        }
        assert!(list("PC", None, &[n(7, 2, true)], &|_| Some("tv-2020".into()))[1].named);
    }

    #[test]
    fn the_glance_names_the_newest_waits_and_says_nothing_more() {
        let agent = |name: &str, state, since| Agent { name: name.into(), project: "p".into(), state, said: "secret".into(), since };
        let g = glance_of(&[agent("a", "waiting", 1), agent("w", "working", 9), agent("b", "waiting", 5), agent("c", "waiting", 2), agent("d", "waiting", 3), agent("e", "waiting", 4), agent("i", "idle", 99)], 6, 2, false);
        assert_eq!((g.waiting.clone(), g.more, g.since, g.working), (["b", "e", "d", "c"].map(String::from).to_vec(), 1, Some(5), 1));
        assert!(!serde_json::to_string(&g).unwrap().contains("secret"));
        assert_eq!(glance_of(&[], 0, 0, false), Glance::default());
    }

    #[test]
    fn a_guess_is_a_hint_and_not_a_kind() {
        let rows = [n(7, 2, true)];
        let heard = HashMap::from([(rows[0].mac, Heard { ports: vec![554], ..Default::default() })]);
        let d = devices_from("PC", None, &rows, &mut Store::default(), &heard, &|_| None);
        assert_eq!((d[1].hint, d[1].kind, d[1].named), (Some(Kind::Camera), None, false));
    }

    #[test]
    fn the_naming_box_starts_from_what_is_known() {
        let rows = [n(7, 2, true)];
        let heard = HashMap::from([(rows[0].mac, Heard { ports: vec![554], ..Default::default() })]);
        let mut store = Store::default();
        let id = store.id_of(rows[0].mac);
        let unnamed = devices_from("PC", None, &rows, &mut store, &heard, &|_| None);
        let b = naming_of(id, store.given(id), Some(&unnamed[1]));
        assert_eq!((b.name.as_str(), b.kind, b.ends), ("", Some(Kind::Camera), Some(7)), "the guess, to be agreed with");
        let network = devices_from("PC", None, &rows, &mut store, &heard, &|_| Some("sample-cam".into()));
        assert_eq!(naming_of(id, store.given(id), Some(&network[1])).name, "sample-cam");
        store.rename(id, "Porch", Kind::Light).unwrap();
        let b = naming_of(id, store.given(id), None);
        assert_eq!((b.name.as_str(), b.kind, b.ends), ("Porch", Some(Kind::Light), None), "what was said wins, even once it has left");
    }

    #[test]
    fn only_the_home_views_windows_may_act() {
        for ok in ["main", "naming", "wallpaper-0", "wallpaper-12"] {
            assert!(may(ok).is_ok(), "{ok}");
        }
        for no in ["panel", "wallpaper", ""] {
            assert!(may(no).is_err(), "{no}");
        }
    }

    #[test]
    fn extras_follow_the_feature() {
        assert_eq!(home_extras().contains(&"cameras"), cfg!(feature = "unofficial-home"));
    }

    #[test]
    fn this_pc_is_first_and_self() {
        let d = list("SAMPLE-PC", None, &[], &|_| None);
        assert_eq!(d.len(), 1);
        assert!(d[0].is_self && d[0].name == "SAMPLE-PC");
    }

    #[test]
    fn gateway_is_router() {
        let d = list("PC", Some(Ipv4Addr::new(192, 0, 2, 1)), &[n(1, 2, true)], &|_| None);
        assert!(d[1].router && d[1].named && d[1].name == "Router");
    }

    #[test]
    fn unnamed_uses_last_octet_only() {
        let d = list("PC", None, &[n(42, 2, true)], &|_| None);
        assert_eq!((d[1].name.as_str(), d[1].ends), ("Unknown device", Some(42)));
        assert!(!d[1].named);
    }

    #[test]
    fn name_drops_domain() {
        let d = list("PC", None, &[n(7, 2, true)], &|_| Some("sample-tv.lan".into()));
        assert_eq!(d[1].name, "sample-tv");
        assert!(d[1].named);
    }

    #[test]
    fn multicast_broadcast_and_stale_are_left_out() {
        let rows = [
            n(9, 0x01, true),
            Neighbour { ip: Ipv4Addr::new(192, 0, 2, 255), mac: [0xff; 6], reachable: true },
            Neighbour { ip: Ipv4Addr::new(192, 0, 2, 8), mac: [0; 6], reachable: true },
            n(10, 2, false),
        ];
        assert_eq!(list("PC", None, &rows, &|_| None).len(), 1);
    }

    #[test]
    fn no_address_in_output() {
        let d = list("PC", None, &[n(42, 2, true)], &|_| None);
        let json = serde_json::to_string(&d).unwrap();
        assert!(!json.contains("192.0.2"));
        assert!(json.contains("\"self\":true"));
    }
}
