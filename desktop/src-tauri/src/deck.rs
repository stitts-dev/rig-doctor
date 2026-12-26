//! A listener for a key deck on this PC: the plugin in desktop/deck reads the panel's numbers from
//! it once a second and sends key presses back.
//!
//! It answers on 127.0.0.1 only, and only when `deck.json` is in the app's data folder, which the
//! deck's install script puts there: a PC without a deck never has the port open. Any website open
//! in a browser can reach localhost too, so every request needs the token from that file.
//!
//! Replies hold counts and measurements, never an address, a session's name or its text. Nothing
//! here can switch the tunnel: that raises a Windows prompt, which would pull a player out of a match.

use crate::panel::{Page, Panel, Snapshot};
use crate::proof::VerdictKind;
use crate::route_auto::MatchRace;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const SETTINGS: &str = "deck.json";
const MARKS: &str = "lag-marks.jsonl";
/// A request has this long to arrive whole, and a reply this long to be taken.
const PATIENCE: Duration = Duration::from_secs(2);
const HEADER_MAX: usize = 8 * 1024;
/// Numbers older than this are not passed on. The panel draws the same line (src/panel.ts).
const STALE_MS: u64 = 5000;
/// A reply this far above the last minute's average is a spike.
const SPIKE_MS: f64 = 30.0;
const GPU_HOT_C: u32 = 85;
/// Counting Claude sessions reads the process list, and the match race reads the match log.
const AGENTS_EVERY: Duration = Duration::from_secs(5);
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

/// The page after the one asked for last. The panel says what it shows only once a second, so a
/// quick second press steps on from the held page, not from what is still on screen.
fn next_page(hold: Option<Page>, shown: Page) -> Page {
    hold.unwrap_or(shown).next()
}

/// How many Claude sessions wait and work, and when the newest of the waiting ones began to.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sessions {
    waiting: usize,
    working: usize,
    since: Option<u64>,
}

fn sessions_of(all: &[crate::home::Agent]) -> Sessions {
    let waiting = || all.iter().filter(|a| a.state == "waiting");
    Sessions { waiting: waiting().count(), working: all.iter().filter(|a| a.state == "working").count(), since: waiting().map(|a| a.since).max() }
}

/// What the keys show.
pub fn state_of(snap: &Snapshot, shown: Page, claude: Sessions, race: Option<&MatchRace>) -> Value {
    let line = &snap.line;
    let spike = match (line.last_ms, line.avg_ms) {
        (Some(last), Some(avg)) => last >= avg + SPIKE_MS,
        _ => false,
    };
    // No history yet means nothing was measured, which is not a lost echo.
    let measured = !line.history.is_empty();
    json!({
        "ok": true,
        "ping": (fresh(snap) && measured).then(|| json!({ "ms": line.last_ms, "online": line.online, "alert": !line.online || line.last_ms.is_none() || spike })),
        "hw": fresh(snap).then(|| json!({
            "gpu_c": snap.gpu.as_ref().map(|g| g.temp_c),
            "cpu_pct": snap.cpu_pct,
            "hot": snap.gpu.as_ref().is_some_and(|g| g.temp_c >= GPU_HOT_C),
        })),
        "panel": fresh(snap).then(|| json!({ "page": snap.hold.unwrap_or(shown), "held": snap.hold.is_some() })),
        "claude": { "waiting": claude.waiting, "working": claude.working, "since": claude.since },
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

/// Saves what the line and the PC were doing, so a lag spike can be looked at after the match.
pub fn mark(dir: &Path, snap: &Snapshot, at_ms: u64, clip: bool) -> Result<(), String> {
    if !fresh(snap) || snap.line.history.is_empty() {
        return Err("Nothing is being measured right now.".into());
    }
    let row = json!({
        "at": at_ms,
        "game": snap.game,
        // Whether NVIDIA was asked to save a clip of the same moment.
        "clip": clip,
        "history": snap.line.history,
        "avg_ms": snap.line.avg_ms,
        "jitter_ms": snap.line.jitter_ms,
        "loss_pct": snap.line.loss_pct,
        "ingame": snap.ingame,
        "gpu": snap.gpu,
        "cpu_pct": snap.cpu_pct,
    });
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(MARKS)).map_err(|e| e.to_string())?;
    file.write_all(format!("{row}\n").as_bytes()).map_err(|e| e.to_string())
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

struct App {
    app: AppHandle,
    dir: PathBuf,
    agents: Cached<Sessions>,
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
        Ok(json!({ "ok": true }))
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

    fn mark(&self) -> Result<Value, String> {
        let mut snap = crate::panel::read(&self.app.state::<Arc<Panel>>())?;
        if snap.mode == "game" && snap.league {
            snap.ingame = crate::matches::live(&self.dir).and_then(|m| crate::panel::ingame_of(&m.samples));
        }
        let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis() as u64;
        let clip = crate::desk::save_if_on();
        mark(&self.dir, &snap, at, clip)?;
        Ok(json!({ "ok": true, "at": at, "clip": clip }))
    }
}

/// Claude's desktop app is a packaged app, so it is opened by its package's id.
#[cfg(windows)]
fn open_claude() -> Result<Value, String> {
    std::process::Command::new("explorer.exe").arg(r"shell:AppsFolder\Claude_pzs8sxrjxfjjc!Claude").spawn().map_err(|e| e.to_string())?;
    Ok(json!({ "ok": true }))
}

#[cfg(not(windows))]
fn open_claude() -> Result<Value, String> {
    Err("Only on Windows.".into())
}

impl Host for App {
    fn state(&self) -> Result<Value, String> {
        let panel = self.app.state::<Arc<Panel>>();
        let snap = crate::panel::read(&panel)?;
        let shown = *panel.shown.lock().map_err(|e| e.to_string())?;
        let agents = cached(&self.agents, AGENTS_EVERY, || sessions_of(&crate::home::agents(false)))?;
        let race = cached(&self.race, RACE_EVERY, || {
            let relays = crate::relay::list(&self.dir).ok()?;
            Some(crate::route_auto::race(&crate::matches::read_log(&self.dir), &crate::route_auto::candidates(&relays)))
        })?;
        let mut state = state_of(&snap, shown, agents, race.as_ref());
        state["mic"] = json!(crate::desk::mic_muted().map(|muted| json!({ "muted": muted })));
        state["desktop"] = json!(crate::desk::desktops().map(|d| json!({ "name": d.name(), "code": d.on_code() })));
        state["clip"] = json!(crate::desk::replay_on().map(|on| json!({ "on": on })));
        state["match"] = json!(*self.game.lock().map_err(|e| e.to_string())?);
        state["globe"] = json!({ "on": crate::wallpaper::on(&self.app) });
        Ok(state)
    }

    fn act(&self, path: &str) -> Option<Result<Value, String>> {
        use tauri_plugin_opener::OpenerExt;
        Some(match path {
            "/panel/net" => self.hold(|_| Ok(Some(Page::Net))),
            "/panel/sys" => self.hold(|_| Ok(Some(Page::Sys))),
            "/panel/next" => self.hold(|p| {
                let held = *p.hold.lock().map_err(|e| e.to_string())?;
                let shown = *p.shown.lock().map_err(|e| e.to_string())?;
                Ok(Some(next_page(held, shown)))
            }),
            "/panel/auto" => self.hold(|_| Ok(None)),
            "/claude" => open_claude(),
            "/open" => crate::wallpaper::wallpaper_open_app(self.app.clone()).map(|_| json!({ "ok": true })),
            "/marks" => self.app.opener().open_path(self.dir.to_string_lossy(), None::<&str>).map(|_| json!({ "ok": true })).map_err(|e| e.to_string()),
            "/mark" => self.mark(),
            "/check" => self.check(),
            "/mic" => crate::desk::toggle_mic().map(|muted| json!({ "ok": true, "muted": muted })),
            "/clip" => crate::desk::clip().map(|saved| json!({ "ok": true, "saved": saved })),
            "/clip/stop" => crate::desk::stop_replay().map(|_| json!({ "ok": true })),
            "/globe" => crate::wallpaper::wallpaper_set(self.app.clone(), !crate::wallpaper::on(&self.app)).map(|s| json!({ "ok": true, "on": s.on })),
            "/work" => crate::desk::toggle_work(&self.work).map(|_| json!({ "ok": true })),
            _ => return None,
        })
    }
}

/// Starts listening when a deck was set up on this PC. Otherwise does nothing.
pub fn start(app: &AppHandle) {
    let dir = crate::app_dir(app);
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
    let game = Arc::new(Mutex::new(None));
    let host = Arc::new(App { app: app.clone(), dir, agents: Mutex::default(), race: Mutex::default(), checking: AtomicBool::new(false), work: set.work, game: game.clone() });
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
                "/mark" => Some(Ok(json!({ "ok": true }))),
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
            gpu: Some(Gpu { temp_c: 34, util_pct: 3, vram_used_gb: 2.0, vram_total_gb: 24.0 }),
            game: Some("League of Legends".into()),
            ..Default::default()
        }
    }

    fn state(s: &Snapshot) -> Value {
        state_of(s, Page::Clock, Sessions { waiting: 1, working: 2, since: Some(5) }, None)
    }

    #[test]
    fn request_without_token_does_nothing() {
        let (port, fake) = up();
        for extra in ["", "X-Rig-Doctor-Token: wrong\r\n"] {
            assert!(ask(port, &format!("POST /mark HTTP/1.1\r\n{extra}\r\n")).starts_with("HTTP/1.1 403"));
            assert!(ask(port, &format!("GET /state HTTP/1.1\r\n{extra}\r\n")).starts_with("HTTP/1.1 403"));
        }
        assert!(ask(port, "OPTIONS /mark HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 204"));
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
        assert!(req("GET", "/mark").starts_with("HTTP/1.1 404"));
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
        assert!(v["ping"].is_null() && v["hw"].is_null() && v["panel"].is_null());
        assert_eq!(v["claude"]["waiting"], 1);
        assert!(state(&Snapshot::default())["ping"].is_null(), "nothing measured yet is not a lost echo");
    }

    #[test]
    fn spike_and_loss_alert() {
        let alert = |last, avg| {
            let mut s = snap();
            s.line.last_ms = last;
            s.line.avg_ms = avg;
            state(&s)["ping"]["alert"].clone()
        };
        assert_eq!(alert(Some(60.0), Some(25.0)), true);
        assert_eq!(alert(Some(54.0), Some(25.0)), false);
        assert_eq!(alert(None, Some(25.0)), true);
    }

    #[test]
    fn quick_presses_step_from_the_held_page() {
        let first = next_page(None, Page::Clock);
        assert_eq!((first, next_page(Some(first), Page::Clock)), (Page::Net, Page::Sys));
        let v = state(&Snapshot { hold: Some(Page::Net), ..snap() });
        assert_eq!(v["panel"], json!({ "page": "net", "held": true }));
    }

    #[test]
    fn since_is_the_newest_waiting_session() {
        let agent = |state, since| crate::home::Agent { name: "n".into(), project: "p".into(), state, said: String::new(), since };
        let s = sessions_of(&[agent("waiting", 10), agent("waiting", 30), agent("working", 99), agent("idle", 98)]);
        assert_eq!(s, Sessions { waiting: 2, working: 1, since: Some(30) });
        assert_eq!(sessions_of(&[agent("working", 99)]).since, None);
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

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rig-doctor-deck-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn mark_appends_one_line_each_without_the_address() {
        let dir = temp("mark");
        mark(&dir, &snap(), 1, true).unwrap();
        mark(&dir, &snap(), 2, false).unwrap();
        let text = std::fs::read_to_string(dir.join(MARKS)).unwrap();
        let rows: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(rows.iter().map(|r| r["at"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2]);
        assert_eq!((&rows[0]["clip"], &rows[1]["clip"]), (&json!(true), &json!(false)));
        for key in ["game", "history", "jitter_ms", "loss_pct", "ingame", "gpu", "cpu_pct"] {
            assert!(rows[0].get(key).is_some(), "{key}");
        }
        assert!(!text.contains("192.0.2.1"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn mark_refuses_stale_numbers() {
        let dir = temp("stale");
        assert!(mark(&dir, &Snapshot { age_ms: 6000, ..snap() }, 1, false).is_err());
        assert!(!dir.join(MARKS).exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
