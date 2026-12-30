//! A listener for a key deck on this PC: the plugin in desktop/deck reads the panel's numbers from
//! it once a second and sends key presses back.
//!
//! It answers on 127.0.0.1 only, and only when `deck.json` is in the app's data folder, which the
//! deck's install script puts there: a PC without a deck never has the port open. Any website open
//! in a browser can reach localhost too, so every request needs the token from that file.
//!
//! Replies hold counts and measurements, never an address, a session's name or its text. Nothing
//! here can switch the tunnel: that raises a Windows prompt, which would pull a player out of a match.

use crate::tarkov::Key;
use crate::panel::{Page, Panel, Snapshot};
use crate::proof::VerdictKind;
use crate::route_auto::MatchRace;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

const SETTINGS: &str = "deck.json";
/// A request has this long to arrive whole, and a reply this long to be taken.
const PATIENCE: Duration = Duration::from_secs(2);
const HEADER_MAX: usize = 8 * 1024;
/// Numbers older than this are not passed on. The panel draws the same line (src/panel.ts).
const STALE_MS: u64 = 5000;
const GPU_HOT_C: u32 = 85;
/// Less than this share of the memory limit left is low. A game loading a map can ask for more.
const MEMORY_LOW: f64 = 0.1;
/// The match race reads the match log.
const RACE_EVERY: Duration = Duration::from_secs(60);
/// How often the running League match is read.
const MATCH_EVERY: Duration = Duration::from_secs(3);

#[derive(Deserialize)]
struct Settings {
    port: u16,
    token: String,
    /// What the coding desktop starts with.
    #[serde(default)]
    work: Vec<crate::desk::Program>,
    /// Whether Instant Replay runs while a game does.
    #[serde(default)]
    auto_clip: bool,
}

/// What the listener answers with. The app is one; the tests use another.
pub trait Host: Send + Sync {
    fn state(&self) -> Result<Value, String>;
    /// Does what a key asks for. None when there is no such action.
    fn act(&self, path: &str) -> Option<Result<Value, String>>;
}

// ---------- pure parts ----------

fn fresh(snap: &Snapshot) -> bool {
    snap.age_ms <= STALE_MS
}

/// The Hardware key's page: a crash nobody has looked at yet, else the numbers. Pressed again on the
/// numbers it goes back to the last crash.
fn hardware_page(hold: Option<Page>, crash: Option<&crate::crash::Crash>) -> Page {
    match crash {
        Some(c) if !c.seen || hold == Some(Page::Sys) => Page::Crash,
        _ => Page::Sys,
    }
}

/// The Power key's page: a new chart nobody has looked at yet, else the power drawn. Pressed again
/// there it goes to the last chart.
fn power_page(hold: Option<Page>, visual: &crate::visual::Visual) -> Page {
    let any = visual.busy || visual.chart.is_some();
    if visual.ready() || (hold == Some(Page::Power) && any) { Page::Visual } else { Page::Power }
}

/// What the keys show.
pub fn state_of(snap: &Snapshot, shown: Page, race: Option<&MatchRace>) -> Value {
    json!({
        "ok": true,
        "hw": fresh(snap).then(|| json!({
            "gpu_c": snap.gpu.as_ref().map(|g| g.temp_c),
            "cpu_pct": snap.cpu_pct,
            "low": snap.commit_limit_gb - snap.commit_gb < snap.commit_limit_gb * MEMORY_LOW,
            "crashed": snap.crash.as_ref().is_some_and(|c| !c.seen),
            "hot": snap.gpu.as_ref().is_some_and(|g| g.temp_c >= GPU_HOT_C),
        })),
        "panel": fresh(snap).then(|| json!({ "page": shown, "held": snap.hold.is_some(), "scene": snap.scene })),
        "visual": { "busy": snap.visual.busy, "ready": snap.visual.ready() },
        // A relay's saved name can be anything, so only which kind of path won is passed on.
        "route": race.map(|r| json!({
            "best": if r.pick.id == "direct" { "direct" } else { "relay" },
            "enough": r.verdict.kind != VerdictKind::Unknown,
            "tie": r.verdict.kind == VerdictKind::None,
        })),
    })
}

/// The player's own score in the running match, from League's Live Client Data API. None until the
/// game has started and says who is playing.
pub fn match_of(all: &Value) -> Option<Value> {
    let name = |p: &Value| p["riotId"].as_str().or(p["summonerName"].as_str()).map(str::to_string);
    let me = name(&all["activePlayer"])?;
    let mine = all["allPlayers"].as_array()?.iter().find(|p| name(p).is_some_and(|n| crate::deaths::same_player(&n, &me)))?;
    let score = |k: &str| mine["scores"][k].as_u64().unwrap_or(0);
    Some(json!({
        "seconds": all["gameData"]["gameTime"].as_f64()?,
        "kills": score("kills"),
        "deaths": score("deaths"),
        "assists": score("assists"),
        "cs": score("creepScore"),
    }))
}

/// Keeps the running match's numbers at hand. Its own thread, because between matches a read waits
/// for a game that isn't there, and the deck must not.
fn watch_match(slot: Arc<Mutex<Option<Value>>>) {
    // The game serves its API on loopback with a self-signed certificate.
    let Ok(client) = reqwest::Client::builder().danger_accept_invalid_certs(true).timeout(Duration::from_secs(1)).build() else { return };
    loop {
        let now = tauri::async_runtime::block_on(async {
            let r = client.get(format!("{}/allgamedata", crate::deaths::API)).send().await.ok()?.error_for_status().ok()?;
            r.json::<Value>().await.ok()
        });
        if let Ok(mut s) = slot.lock() {
            *s = now.as_ref().and_then(match_of);
        }
        std::thread::sleep(MATCH_EVERY);
    }
}

// ---------- the listener ----------

/// Reads a request's head: its method, path and token. None when it is late, too big or not HTTP.
fn read_head(stream: &mut TcpStream) -> Option<(String, String, Option<String>)> {
    let deadline = Instant::now() + PATIENCE;
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = deadline.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
        stream.set_read_timeout(Some(left)).ok()?;
        let n = stream.read(&mut buf).ok().filter(|n| *n > 0)?;
        head.extend_from_slice(&buf[..n]);
        if head.len() > HEADER_MAX {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&head);
    let mut lines = text.lines();
    let mut first = lines.next()?.split_whitespace();
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let token = lines.take_while(|l| !l.is_empty()).filter_map(|l| l.split_once(':')).find(|(k, _)| k.trim().eq_ignore_ascii_case("x-rig-doctor-token")).map(|(_, v)| v.trim().to_string());
    Some((method, path, token))
}

fn answer(stream: &mut TcpStream, token: &str, host: &dyn Host) {
    let Some((method, path, sent)) = read_head(stream) else { return };
    let failed = |e: String| ("500 Internal Server Error", json!({ "ok": false, "error": e }));
    let (status, body) = if method == "OPTIONS" {
        // The browser asks first whether it may send the token header. This does nothing by itself.
        ("204 No Content", Value::Null)
    } else if sent.as_deref() != Some(token) {
        ("403 Forbidden", json!({ "ok": false, "error": "Wrong token." }))
    } else if method == "GET" && path == "/state" {
        host.state().map_or_else(failed, |v| ("200 OK", v))
    } else {
        match (method == "POST").then(|| host.act(&path)).flatten() {
            Some(done) => done.map_or_else(failed, |v| ("200 OK", v)),
            None => ("404 Not Found", json!({ "ok": false, "error": "No such action." })),
        }
    };
    let body = if body.is_null() { String::new() } else { body.to_string() };
    let _ = stream.set_write_timeout(Some(PATIENCE));
    let _ = stream.write_all(
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST\r\nAccess-Control-Allow-Headers: X-Rig-Doctor-Token\r\nAccess-Control-Allow-Private-Network: true\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    );
}

/// Answers until the app closes. Each request has its own thread, so a client that says nothing
/// holds up nobody.
pub fn serve(listener: TcpListener, token: String, host: Arc<dyn Host>) {
    let token: Arc<str> = token.into();
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let (token, host) = (token.clone(), host.clone());
        std::thread::spawn(move || answer(&mut stream, &token, &*host));
    }
}

// ---------- the app ----------

type Cached<T> = Mutex<Option<(Instant, T)>>;

/// The value kept from last time while it is younger than `every`, else a new one.
fn cached<T: Clone>(slot: &Cached<T>, every: Duration, make: impl FnOnce() -> T) -> Result<T, String> {
    let mut slot = slot.lock().map_err(|e| e.to_string())?;
    if let Some((_, v)) = slot.as_ref().filter(|(at, _)| at.elapsed() < every) {
        return Ok(v.clone());
    }
    let v = make();
    *slot = Some((Instant::now(), v.clone()));
    Ok(v)
}

pub struct App {
    app: AppHandle,
    dir: PathBuf,
    race: Cached<Option<MatchRace>>,
    checking: AtomicBool,
    work: Vec<crate::desk::Program>,
    game: Arc<Mutex<Option<Value>>>,
}

impl App {
    fn hold(&self, pick: impl FnOnce(&Panel) -> Result<Option<Page>, String>) -> Result<Value, String> {
        let panel = self.app.state::<Arc<Panel>>();
        let page = pick(&panel)?;
        *panel.hold.lock().map_err(|e| e.to_string())? = page;
        *panel.hold_in_game.lock().map_err(|e| e.to_string())? = crate::panel::read(&panel)?.mode == "game";
        *panel.pressed.lock().map_err(|e| e.to_string())? = Some(Instant::now());
        if let Some(page) = page {
            // The key that was pressed lights now. The mini screen corrects this if it shows another.
            *panel.shown.lock().map_err(|e| e.to_string())? = page;
        }
        if let Some(c) = panel.crash.lock().map_err(|e| e.to_string())?.as_mut() {
            c.pinned = false;
            c.seen |= page == Some(Page::Crash);
        }
        // The mini screen asks once a second. A press shows now.
        let _ = self.app.emit_to(crate::panel::LABEL, crate::panel::LOOK, ());
        Ok(json!({ "ok": true }))
    }

    fn tarkov(&self) -> Option<crate::tarkov::Tarkov> {
        self.app.state::<Arc<crate::tarkov::Watch>>().now()
    }

    fn hold_tarkov(&self, page: Page) -> Result<Value, String> {
        self.tarkov().ok_or("Tarkov isn't running.")?;
        self.hold(|_| Ok(Some(page)))
    }

    /// A key for Tarkov's map and quest pages, acting on the page that is up.
    fn steer(&self, key: Key) -> Result<Value, String> {
        let panel = self.app.state::<Arc<Panel>>();
        let held = crate::panel::read(&panel)?.hold;
        let shown = *panel.shown.lock().map_err(|e| e.to_string())?;
        let on = held.unwrap_or(shown);
        if let (Page::Gunsmith, Key::Next | Key::Previous) = (on, key) {
            self.store().step(if key == Key::Next { 1 } else { -1 });
            return self.hold(|_| Ok(Some(on)));
        }
        let page = self.app.state::<Arc<crate::tarkov::Watch>>().press(key, on)?;
        self.hold(|_| Ok(Some(page)))
    }

    /// A key for the coach's pages, acting on the page that is up.
    fn coach(&self, key: crate::coach::Key) -> Result<Value, String> {
        let panel = self.app.state::<Arc<Panel>>();
        let held = crate::panel::read(&panel)?.hold;
        let shown = *panel.shown.lock().map_err(|e| e.to_string())?;
        let page = self.app.state::<Arc<crate::coach::Watch>>().press(key, held.unwrap_or(shown))?;
        self.hold(|_| Ok(Some(page)))
    }

    /// Brings up the items page. The news on it is then seen, or cleared.
    fn items(&self, clear: bool) -> Result<Value, String> {
        self.app.state::<Arc<crate::tarkov::Watch>>().looked(clear)?;
        self.hold_tarkov(Page::Items)
    }

    fn store(&self) -> Arc<crate::loadout::Store> {
        self.app.state::<Arc<crate::loadout::Store>>().inner().clone()
    }

    /// Whether there are guns to build, and no raid on to keep the player from it.
    fn building(&self) -> bool {
        !self.tarkov().is_some_and(|t| t.raid.is_some()) && self.store().any()
    }

    /// Opens the picked quest's wiki page in the browser, or that of the build on screen.
    fn wiki(&self) -> Result<Value, String> {
        use tauri_plugin_opener::OpenerExt;
        let now = self.tarkov().ok_or("Tarkov isn't running.")?;
        let shown = *self.app.state::<Arc<Panel>>().shown.lock().map_err(|e| e.to_string())?;
        let page = if shown == Page::Gunsmith { self.store().wiki() } else { now.wiki().map(String::from) };
        let page = page.ok_or("Pick a quest first.")?;
        self.app.opener().open_url(page, None::<&str>).map_err(|e| e.to_string())?;
        Ok(json!({ "ok": true }))
    }

    /// Opens Windows' own snipping overlay by its address. League drops a Win+Shift+S that a program
    /// pressed, so the shortcut never reached Windows while it was in front.
    fn snip(&self) -> Result<Value, String> {
        use tauri_plugin_opener::OpenerExt;
        if !cfg!(windows) {
            return Err("Only on Windows.".into());
        }
        self.app.opener().open_url("ms-screenclip:", None::<&str>).map_err(|e| e.to_string())?;
        Ok(json!({ "ok": true }))
    }

    /// Has Claude pick a chart, on a thread of its own, and brings its page up meanwhile.
    fn visual(&self) -> Result<Value, String> {
        let panel = self.app.state::<Arc<Panel>>().inner().clone();
        let begun = panel.visual.lock().map_err(|e| e.to_string())?.start();
        if begun {
            let (app, dir) = (self.app.clone(), self.dir.clone());
            std::thread::spawn(move || {
                let raids = app.state::<Arc<crate::tarkov::Watch>>().played();
                let power: Vec<_> = panel.power.lock().map(|p| p.iter().copied().collect()).unwrap_or_default();
                let before = panel.visual.lock().map(|v| v.before()).unwrap_or_default();
                let made = crate::visual::make(&raids, &crate::matches::read_log(&dir), &power, &before);
                if let Ok(mut v) = panel.visual.lock() {
                    v.finish(made);
                }
                let _ = app.emit_to(crate::panel::LABEL, crate::panel::LOOK, ());
            });
        }
        self.hold(|_| Ok(Some(Page::Visual)))
    }

    /// Takes a picture of every screen, has Claude answer on a thread of its own, and brings the
    /// chat's page up meanwhile.
    fn chat(&self) -> Result<Value, String> {
        let panel = self.app.state::<Arc<Panel>>().inner().clone();
        if !panel.chat.lock().map_err(|e| e.to_string())?.busy {
            let shots = crate::chat::shots();
            let mut chat = panel.chat.lock().map_err(|e| e.to_string())?;
            match shots {
                // A second press came while the pictures were taken.
                _ if chat.busy => {}
                Err(why) => chat.fail(why),
                Ok(shots) => {
                    chat.start(&shots);
                    drop(chat);
                    let (app, dir, brief, to) = (self.app.clone(), self.dir.join("chat"), self.app.state::<Arc<crate::coach::Watch>>().brief(), panel.clone());
                    let begun = std::thread::Builder::new().spawn(move || {
                        let said = crate::chat::ask(&dir, &shots, &brief);
                        if let Ok(mut c) = to.chat.lock() {
                            c.finish(said);
                        }
                        let _ = app.emit_to(crate::panel::LABEL, crate::panel::LOOK, ());
                    });
                    if let Err(e) = begun {
                        panel.chat.lock().map_err(|e| e.to_string())?.finish(Err(e.to_string()));
                    }
                }
            }
        }
        self.hold(|_| Ok(Some(Page::Chat)))
    }

    fn check(&self) -> Result<Value, String> {
        if self.checking.swap(true, Ordering::SeqCst) {
            return Err("Already checking.".into());
        }
        let r = crate::route_auto::check_blocking(&self.dir, &[], 5, 0, None);
        self.checking.store(false, Ordering::SeqCst);
        let path = if r.path == "direct" { "direct" } else { "relay" };
        Ok(json!({ "ok": true, "path": path, "ms": r.score.median }))
    }

}

impl Host for App {
    fn state(&self) -> Result<Value, String> {
        let panel = self.app.state::<Arc<Panel>>();
        let mut snap = crate::panel::read(&panel)?;
        let tarkov = self.tarkov();
        snap.scene = crate::panel::scene_of(&snap, tarkov.as_ref().map(|t| t.raid.is_some()));
        let shown = *panel.shown.lock().map_err(|e| e.to_string())?;
        let race = cached(&self.race, RACE_EVERY, || {
            let relays = crate::relay::list(&self.dir).ok()?;
            Some(crate::route_auto::race(&crate::matches::read_log(&self.dir), &crate::route_auto::candidates(&relays)))
        })?;
        let mut state = state_of(&snap, shown, race.as_ref());
        state["overlay"] = json!({ "on": crate::desk::overlay_on() });
        state["desktop"] = json!(crate::desk::desktops().map(|d| json!({ "name": d.name(), "code": d.on_code() })));
        state["clip"] = json!(crate::desk::replay_on().map(|on| json!({ "on": on })));
        state["match"] = json!(*self.game.lock().map_err(|e| e.to_string())?);
        // The mini screen has the quests. The keys have room for the raid.
        let building = self.building();
        state["tarkov"] = json!(tarkov.map(|t| json!({ "front": snap.game.as_deref() == Some("Escape from Tarkov"), "raid": t.raid, "last": t.last, "picked": t.view.quest.is_some(), "quests": t.view.quests, "found": t.found, "builds": building, "kits": !t.kits.all.is_empty(), "news": t.news.fresh })));
        state["chat"] = json!({ "busy": snap.chat.busy, "any": snap.chat.any(), "ready": snap.chat.ready() });
        state["coach"] = json!(self.app.state::<Arc<crate::coach::Watch>>().now().map(|c| json!({ "front": snap.league && snap.mode == "game", "on": c.on, "any": c.home.is_some(), "fresh": c.fresh })));
        state["globe"] = json!({ "on": crate::wallpaper::on(&self.app) });
        Ok(state)
    }

    fn act(&self, path: &str) -> Option<Result<Value, String>> {
        Some(match path {
            "/panel/net" => self.hold(|_| Ok(Some(Page::Net))),
            "/panel/sys" => self.hold(|p| {
                let held = crate::panel::read(p)?.hold;
                Ok(Some(hardware_page(held, p.crash.lock().map_err(|e| e.to_string())?.as_ref())))
            }),
            "/panel/power" => self.hold(|p| {
                let now = crate::panel::read(p)?;
                Ok(Some(power_page(now.hold, &now.visual)))
            }),
            "/visual" => self.visual(),
            "/panel/raid" => self.hold_tarkov(Page::Raid),
            "/panel/quests" => self.hold_tarkov(Page::Quests),
            "/panel/items" => self.items(false),
            "/tarkov/items/clear" => self.items(true),
            "/panel/kits" => self.hold_tarkov(Page::Kits),
            "/panel/gunsmith" if !self.building() => Err("No gun to build.".into()),
            "/panel/gunsmith" => self.hold(|_| Ok(Some(Page::Gunsmith))),
            "/panel/history" => self.hold_tarkov(Page::History),
            "/tarkov/map" => self.steer(Key::Map),
            "/tarkov/map/other" => self.steer(Key::OtherMap),
            "/tarkov/zoom" => self.steer(Key::Zoom),
            "/tarkov/layer" => self.steer(Key::Layer),
            "/tarkov/extracts" => match self.app.state::<Arc<crate::tarkov::Watch>>().read_extracts() {
                Ok(true) => self.hold_tarkov(Page::Map),
                Ok(false) => Err("The list isn't up. Press O twice first.".into()),
                Err(e) => Err(e),
            },
            "/tarkov/next" => self.steer(Key::Next),
            "/tarkov/previous" => self.steer(Key::Previous),
            "/tarkov/wiki" => self.wiki(),
            "/panel/call" => self.app.state::<Arc<crate::coach::Watch>>().newest().and_then(|page| self.hold(|_| Ok(Some(page)))),
            "/chat/new" => self.chat(),
            "/panel/chat" => self.hold(|p| {
                let mut chat = p.chat.lock().map_err(|e| e.to_string())?;
                chat.look_back();
                if chat.any() { Ok(Some(Page::Chat)) } else { Err("There is no chat yet.".into()) }
            }),
            "/chat/open" => {
                let chat = crate::panel::read(&self.app.state::<Arc<Panel>>()).map(|s| s.chat);
                chat.and_then(|c| crate::chat::open(&c, &self.dir.join("chat"))).map(|_| json!({ "ok": true }))
            }
            "/coach/view" => self.coach(crate::coach::Key::View),
            "/coach/previous" => self.coach(crate::coach::Key::Previous),
            "/coach/next" => self.coach(crate::coach::Key::Next),
            "/coach/toggle" => self.app.state::<Arc<crate::coach::Watch>>().toggle().map(|on| json!({ "ok": true, "on": on })),
            "/panel/next" => self.hold(|p| {
                let held = crate::panel::read(p)?.hold;
                let shown = *p.shown.lock().map_err(|e| e.to_string())?;
                Ok(Some(held.unwrap_or(shown).next(self.tarkov().is_some(), self.building(), self.app.state::<Arc<crate::coach::Watch>>().now().as_ref())))
            }),
            "/panel/previous" => self.hold(|p| {
                let held = crate::panel::read(p)?.hold;
                let shown = *p.shown.lock().map_err(|e| e.to_string())?;
                Ok(Some(held.unwrap_or(shown).previous(self.tarkov().is_some(), self.building(), self.app.state::<Arc<crate::coach::Watch>>().now().as_ref())))
            }),
            "/panel/auto" => {
                self.app.state::<Arc<crate::coach::Watch>>().auto();
                self.hold(|_| Ok(None))
            }
            "/open" => crate::wallpaper::wallpaper_open_app(self.app.clone()).map(|_| json!({ "ok": true })),
            "/arrange/split" => crate::arrange::arrange(crate::arrange::Layout::Split).map(|n| json!({ "ok": true, "windows": n })),
            "/arrange/main" => crate::arrange::arrange(crate::arrange::Layout::Main).map(|n| json!({ "ok": true, "windows": n })),
            "/arrange/grid" => crate::arrange::arrange(crate::arrange::Layout::Grid).map(|n| json!({ "ok": true, "windows": n })),
            "/arrange/undo" => crate::arrange::undo().map(|n| json!({ "ok": true, "windows": n })),
            "/check" => self.check(),
            "/overlay" => crate::desk::toggle_overlay().map(|on| json!({ "ok": true, "on": on })),
            "/clip" => crate::desk::clip().map(|saved| json!({ "ok": true, "saved": saved })),
            "/clip/stop" => crate::desk::stop_replay().map(|_| json!({ "ok": true })),
            "/snip" => self.snip(),
            "/globe" => crate::wallpaper::wallpaper_set(self.app.clone(), !crate::wallpaper::on(&self.app)).map(|s| json!({ "ok": true, "on": s.on })),
            "/work" => crate::desk::toggle_work(&self.work).map(|_| json!({ "ok": true })),
            _ => return None,
        })
    }
}

/// The keys the app's own window has too: the ones that only change what the mini screen shows.
const IN_WINDOW: &[&str] = &[
    "/panel/raid", "/panel/quests", "/panel/items", "/panel/kits", "/panel/gunsmith", "/panel/history", "/panel/net", "/panel/sys", "/panel/auto",
    "/tarkov/map", "/tarkov/map/other", "/tarkov/zoom", "/tarkov/layer", "/tarkov/previous", "/tarkov/next", "/tarkov/wiki",
];

/// Presses a key from the app's own window. It needs no deck.
#[tauri::command(async)]
pub fn deck_press(host: tauri::State<'_, Arc<App>>, key: String) -> Result<Value, String> {
    if !IN_WINDOW.contains(&key.as_str()) {
        return Err("No such key.".into());
    }
    host.act(&key).unwrap_or_else(|| Err("No such key.".into()))
}

/// Gets the keys ready, and listens for a deck when one was set up on this PC.
pub fn start(app: &AppHandle) {
    let dir = crate::app_dir(app);
    let game = Arc::new(Mutex::new(None));
    let host = |work| Arc::new(App { app: app.clone(), dir: dir.clone(), race: Mutex::default(), checking: AtomicBool::new(false), work, game: game.clone() });
    app.manage(host(Vec::new()));
    let Ok(text) = std::fs::read_to_string(dir.join(SETTINGS)) else { return };
    let set: Settings = match serde_json::from_str(&text) {
        Ok(s) => s,
        Err(e) => return eprintln!("deck: {SETTINGS}: {e}"),
    };
    if set.token.len() < 32 {
        return eprintln!("deck: the token in {SETTINGS} is too short");
    }
    let listener = match TcpListener::bind((Ipv4Addr::LOCALHOST, set.port)) {
        Ok(l) => l,
        Err(e) => return eprintln!("deck: port {}: {e}", set.port),
    };
    let host = host(set.work);
    std::thread::spawn(move || watch_match(game));
    if set.auto_clip {
        std::thread::spawn(crate::desk::follow_games);
    }
    std::thread::spawn(move || serve(listener, set.token, host));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panel::{Gpu, Line};

    #[derive(Default)]
    struct Fake(Mutex<Vec<String>>);
    impl Host for Fake {
        fn state(&self) -> Result<Value, String> {
            self.0.lock().unwrap().push("state".into());
            Ok(json!({ "ok": true }))
        }
        fn act(&self, path: &str) -> Option<Result<Value, String>> {
            self.0.lock().unwrap().push(path.into());
            match path {
                "/works" => Some(Ok(json!({ "ok": true }))),
                "/fails" => Some(Err("no".into())),
                _ => None,
            }
        }
    }

    fn up() -> (u16, Arc<Fake>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = Arc::new(Fake::default());
        let host = fake.clone();
        std::thread::spawn(move || serve(listener, "secret".into(), host));
        (port, fake)
    }

    fn ask(port: u16, request: &str) -> String {
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
        let _ = s.write_all(request.as_bytes());
        let mut out = Vec::new();
        let _ = s.read_to_end(&mut out);
        String::from_utf8_lossy(&out).into_owned()
    }

    fn snap() -> Snapshot {
        Snapshot {
            line: Line { target: "192.0.2.1".into(), last_ms: Some(17.0), avg_ms: Some(16.0), jitter_ms: Some(1.0), loss_pct: 0.0, online: true, history: vec![Some(15.0), None, Some(17.0)] },
            cpu_pct: 10.0,
            gpu: Some(Gpu { temp_c: 34, util_pct: 3, vram_used_gb: 2.0, vram_total_gb: 24.0, power_w: None }),
            game: Some("League of Legends".into()),
            ..Default::default()
        }
    }

    fn state(s: &Snapshot) -> Value {
        state_of(s, Page::Clock, None)
    }

    #[test]
    fn request_without_token_does_nothing() {
        let (port, fake) = up();
        for extra in ["", "X-Rig-Doctor-Token: wrong\r\n"] {
            assert!(ask(port, &format!("POST /works HTTP/1.1\r\n{extra}\r\n")).starts_with("HTTP/1.1 403"));
            assert!(ask(port, &format!("GET /state HTTP/1.1\r\n{extra}\r\n")).starts_with("HTTP/1.1 403"));
        }
        assert!(ask(port, "OPTIONS /works HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 204"));
        assert!(fake.0.lock().unwrap().is_empty());
    }

    #[test]
    fn state_needs_token_and_returns_json() {
        let (port, _) = up();
        let r = ask(port, "GET /state HTTP/1.1\r\nx-rig-doctor-token: secret\r\n\r\n");
        assert!(r.starts_with("HTTP/1.1 200"), "{r}");
        assert!(r.contains("Access-Control-Allow-Origin: *"));
        assert!(r.ends_with(r#"{"ok":true}"#));
    }

    #[test]
    fn unknown_path_is_404_and_a_failure_is_500() {
        let (port, fake) = up();
        let req = |m: &str, p: &str| ask(port, &format!("{m} {p} HTTP/1.1\r\nX-Rig-Doctor-Token: secret\r\n\r\n"));
        assert!(req("POST", "/nope").starts_with("HTTP/1.1 404"));
        assert!(req("POST", "/fails").starts_with("HTTP/1.1 500"));
        fake.0.lock().unwrap().clear();
        // Reading a page never does something.
        assert!(req("GET", "/works").starts_with("HTTP/1.1 404"));
        assert!(fake.0.lock().unwrap().is_empty());
    }

    #[test]
    fn silent_client_does_not_block() {
        let (port, _) = up();
        let _silent = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let t = Instant::now();
        assert!(ask(port, "GET /state HTTP/1.1\r\nX-Rig-Doctor-Token: secret\r\n\r\n").starts_with("HTTP/1.1 200"));
        assert!(t.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn oversized_header_is_dropped() {
        let (port, fake) = up();
        assert_eq!(ask(port, &format!("GET /state HTTP/1.1\r\nX-Rig-Doctor-Token: secret\r\nX: {}\r\n\r\n", "a".repeat(9 * 1024))), "");
        assert!(fake.0.lock().unwrap().is_empty());
    }

    #[test]
    fn stale_snapshot_has_no_numbers() {
        let v = state(&Snapshot { age_ms: 6000, ..snap() });
        assert!(v["hw"].is_null() && v["panel"].is_null());
    }

    #[test]
    fn the_page_on_screen_is_told_with_its_scene() {
        let v = state(&Snapshot { hold: Some(Page::Net), ..snap() });
        assert_eq!(v["panel"], json!({ "page": "clock", "held": true, "scene": "desk" }), "the page on screen, whatever is held");
    }

    #[test]
    fn hardware_key_brings_up_a_crash_first() {
        let crash = |seen| crate::crash::Crash { game: "G".into(), at: String::new(), cause: crate::crash::Cause::Crashed, module: None, times: 1, memory: None, gpu_c: None, pinned: true, seen };
        assert_eq!(hardware_page(None, None), Page::Sys);
        assert_eq!(hardware_page(Some(Page::Sys), None), Page::Sys);
        assert_eq!(hardware_page(None, Some(&crash(false))), Page::Crash);
        assert_eq!(hardware_page(Some(Page::Crash), Some(&crash(true))), Page::Sys);
        assert_eq!(hardware_page(Some(Page::Sys), Some(&crash(true))), Page::Crash);
        let hw = |s: Snapshot| state(&s)["hw"].clone();
        assert_eq!(hw(Snapshot { crash: Some(crash(false)), ..snap() })["crashed"], true);
        assert_eq!(hw(Snapshot { commit_gb: 72.0, commit_limit_gb: 79.1, ..snap() })["low"], true);
        assert_eq!(hw(Snapshot { commit_gb: 64.0, commit_limit_gb: 79.1, ..snap() })["low"], false);
        assert_eq!(hw(snap())["low"], false, "not read yet");
    }

    #[test]
    fn power_key_brings_up_a_new_chart_first() {
        let mut v = crate::visual::Visual::default();
        assert_eq!(power_page(None, &v), Page::Power);
        assert_eq!(power_page(Some(Page::Power), &v), Page::Power, "no chart to go to");
        v.start();
        assert_eq!(power_page(None, &v), Page::Power);
        assert_eq!(power_page(Some(Page::Power), &v), Page::Visual);
        v.finish(Err("no".into()));
        assert_eq!(power_page(None, &v), Page::Visual);
        v.seen = true;
        assert_eq!(power_page(Some(Page::Visual), &v), Page::Power);
    }

    #[test]
    fn match_is_the_players_own_score() {
        let player = |id: &str, k: u32| json!({ "riotId": id, "scores": { "kills": k, "deaths": 2, "assists": 7, "creepScore": 110 } });
        let all = json!({ "activePlayer": { "riotId": "Me#NA1" }, "allPlayers": [player("Me#EUW", 1), player("Me#NA1", 5)], "gameData": { "gameTime": 929.7 } });
        assert_eq!(match_of(&all).unwrap(), json!({ "seconds": 929.7, "kills": 5, "deaths": 2, "assists": 7, "cs": 110 }));
        assert_eq!(match_of(&json!({ "gameData": { "gameTime": 0.03 } })), None, "still loading");
    }

    #[test]
    fn state_holds_no_address() {
        assert!(!state(&snap()).to_string().contains("192.0.2.1"));
    }
}
