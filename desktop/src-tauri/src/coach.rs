//! What the deck and the mini screen show of Voxren's coaching while League runs: the call, the lane
//! plan, the two laners, and in Arena the cards or items to weigh up.
//!
//! Voxren's companion on this PC serves it on localhost, read-only: asking never costs a coach
//! answer, and no player's name is in it. Its port is in a file its launcher keeps while it runs.
//! Pictures are Riot's own, from Data Dragon, kept on disk once fetched.

use crate::panel::{Page, Panel};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

const GAME: &str = "League of Legends.exe";
const EVERY: Duration = Duration::from_secs(1);
const IDLE_EVERY: Duration = Duration::from_secs(5);
/// Voxren answers from memory. One that takes longer than this isn't well.
const PATIENCE: Duration = Duration::from_secs(2);
/// This many answers missed in a row before its pages go: a restart of Voxren takes longer, a hiccup doesn't.
const MISSES: u32 = 5;
/// The game clock this far behind the last call is another game's.
const REWIND_S: u32 = 30;
/// Calls of one game kept to step back through.
const CALLS_MAX: usize = 100;
/// Rows of the plan on screen at once. The page draws the same number (src/coach.ts).
const ROWS: usize = 4;

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Side {
    champion: String,
    level: u32,
    cs: u32,
    kills: u32,
    deaths: u32,
    assists: u32,
    items: Vec<u32>,
    spells: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Row {
    label: String,
    cue: Option<String>,
    action: String,
    art: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default, rename_all(deserialize = "camelCase"))]
pub struct Call {
    n: u32,
    moment: String,
    at_sec: u32,
    action: String,
    why: Option<String>,
    fact: Option<String>,
    about: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Offer {
    name: String,
    tier: String,
    id: Option<u32>,
    note: Option<String>,
    coach: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Board {
    cards: bool,
    gold: Option<u32>,
    sub: Option<String>,
    about: Option<String>,
    coach: Option<String>,
    rows: Vec<Offer>,
}

/// Voxren's answer.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
struct Feed {
    on: bool,
    /// None when there is nothing to show.
    mode: Option<String>,
    sec: u32,
    me: Option<Side>,
    foe: Option<Side>,
    call: Option<Call>,
    plan: Vec<Row>,
    arena: Option<Board>,
}

/// What the page draws and the deck goes by.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Coach {
    /// Voxren's own Live coaching setting.
    pub on: bool,
    /// The first page with something on it. None when there is nothing to show.
    pub home: Option<Page>,
    /// There is a call or a board the player hasn't looked at.
    pub fresh: bool,
    sec: u32,
    me: Option<Side>,
    foe: Option<Side>,
    /// The call to show, and how many newer ones there are.
    call: Option<Call>,
    back: usize,
    plan: Vec<Row>,
    /// The first of the plan's rows to show.
    from: usize,
    arena: Option<Board>,
}

impl Coach {
    pub fn has(&self, page: Page) -> bool {
        match page {
            Page::Call => self.call.is_some() || self.arena.is_some(),
            Page::Plan => !self.plan.is_empty(),
            Page::Matchup => self.me.is_some() && self.foe.is_some(),
            _ => false,
        }
    }
}

/// What Claude is told of the match beside the pictures (src/chat.rs). No player's name is in it.
fn brief(h: &Held) -> String {
    let Some(f) = &h.feed else { return "Nothing more is known of the match.".into() };
    let side = |s: &Side| format!("{} level {}, {} farm, {}/{}/{}", s.champion, s.level, s.cs, s.kills, s.deaths, s.assists);
    let mut out = vec![format!("Game clock {}:{:02}.", f.sec / 60, f.sec % 60)];
    out.extend(f.me.as_ref().map(|s| format!("The player: {}.", side(s))));
    out.extend(f.foe.as_ref().map(|s| format!("Their lane opponent: {}.", side(s))));
    out.extend(h.calls.last().map(|c| format!("Their coach's last call, at {}:{:02}: {}{}", c.at_sec / 60, c.at_sec % 60, c.action, c.why.as_ref().map(|w| format!(" ({w})")).unwrap_or_default())));
    out.extend(f.plan.iter().map(|r| format!("Lane plan, {}: {}{}", r.label, r.cue.as_ref().map(|c| format!("{c}: ")).unwrap_or_default(), r.action)));
    if let Some(b) = &f.arena {
        out = vec![if b.cards { "Arena. Cards on offer, with a rating:".into() } else { "Arena. What the shop's guide suggests, with a rating:".to_string() }];
        out.extend(b.rows.iter().map(|r| format!("{} ({}) {}", r.name, r.tier, r.coach.as_ref().or(r.note.as_ref()).cloned().unwrap_or_default())));
    }
    out.join("\n")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    View,
    Previous,
    Next,
}

#[derive(Default)]
struct Held {
    feed: Option<Feed>,
    /// This game's calls, oldest first.
    calls: Vec<Call>,
    back: usize,
    from: usize,
    /// What the player has looked at last: see `newest`.
    seen: String,
}

impl Held {
    /// Names the newest thing on the call page, to tell whether it was looked at.
    fn newest(&self) -> String {
        match (self.feed.as_ref().and_then(|f| f.arena.as_ref()), self.calls.last()) {
            (Some(b), _) => b.rows.iter().map(|r| r.name.as_str()).collect::<Vec<_>>().join("|"),
            (None, Some(c)) => format!("{}:{}", c.n, c.at_sec),
            _ => String::new(),
        }
    }

    fn put(&mut self, feed: Feed) {
        let me = |f: &Feed| f.me.as_ref().map(|m| m.champion.clone());
        // A read with no game in it says nothing about whose game it is.
        if feed.mode.is_some() {
            let other = self.calls.last().is_some_and(|c| feed.sec + REWIND_S < c.at_sec) || self.feed.as_ref().is_some_and(|f| f.mode.is_some() && (f.mode != feed.mode || me(f) != me(&feed)));
            if other {
                (self.calls, self.back, self.from) = (Vec::new(), 0, 0);
            }
        }
        // Switched off, its calls are over: on again later, an old one is no longer the call.
        if !feed.on {
            (self.calls, self.back) = (Vec::new(), 0);
        }
        if let Some(c) = &feed.call {
            if self.calls.last().is_none_or(|l| (l.n, l.at_sec) != (c.n, c.at_sec)) {
                self.calls.push(c.clone());
                if self.calls.len() > CALLS_MAX {
                    self.calls.remove(0);
                }
                // An older one the player stepped back to stays up.
                if self.back > 0 {
                    self.back = (self.back + 1).min(self.calls.len() - 1);
                }
            }
        }
        if self.from >= feed.plan.len() {
            self.from = 0;
        }
        self.feed = Some(feed);
    }

    fn now(&self) -> Option<Coach> {
        let f = self.feed.as_ref()?;
        if !f.on || f.mode.is_none() {
            return Some(Coach { on: f.on, ..Coach::default() });
        }
        let call = if f.arena.is_some() { None } else { self.calls.iter().rev().nth(self.back).cloned() };
        let mut c = Coach { on: true, home: None, fresh: false, sec: f.sec, me: f.me.clone(), foe: f.foe.clone(), call, back: self.back, plan: f.plan.clone(), from: self.from, arena: f.arena.clone() };
        c.home = [Page::Call, Page::Plan].into_iter().find(|p| c.has(*p));
        let newest = self.newest();
        c.fresh = !newest.is_empty() && newest != self.seen;
        Some(c)
    }

    /// Takes a key's press on `page` and says which page shows the result.
    fn press(&mut self, key: Key, page: Page) -> Option<Page> {
        let c = self.now()?;
        if key == Key::View {
            const VIEWS: [Page; 3] = [Page::Call, Page::Plan, Page::Matchup];
            // From a page that isn't the coach's, the first of them.
            let at = VIEWS.iter().position(|p| *p == page).map_or(0, |i| i + 1);
            self.back = 0;
            return (0..VIEWS.len()).map(|i| VIEWS[(at + i) % VIEWS.len()]).find(|p| c.has(*p));
        }
        if page == Page::Plan || !c.has(Page::Call) {
            let sets = c.plan.len().div_ceil(ROWS);
            if sets == 0 {
                return None;
            }
            // Coming from another page, the first press only brings the plan up.
            if page == Page::Plan {
                let set = self.from / ROWS + if key == Key::Next { 1 } else { sets - 1 };
                self.from = set % sets * ROWS;
            }
            return Some(Page::Plan);
        }
        if page == Page::Call && c.arena.is_none() {
            self.back = if key == Key::Next { self.back.saturating_sub(1) } else { (self.back + 1).min(self.calls.len() - 1) };
        }
        Some(Page::Call)
    }
}

/// What the deck and the mini screen read. Empty while League or Voxren isn't running.
#[derive(Default)]
pub struct Watch {
    held: Mutex<Held>,
    port: Mutex<Option<u16>>,
}

impl Watch {
    pub fn now(&self) -> Option<Coach> {
        self.held.lock().ok()?.now()
    }

    pub fn brief(&self) -> String {
        self.held.lock().map(|h| brief(&h)).unwrap_or_default()
    }

    pub fn press(&self, key: Key, page: Page) -> Result<Page, String> {
        self.held.lock().map_err(|e| e.to_string())?.press(key, page).ok_or_else(|| "The coach has nothing to show.".into())
    }

    /// The newest call, which a press of the Match key asks for.
    pub fn newest(&self) -> Result<Page, String> {
        let mut held = self.held.lock().map_err(|e| e.to_string())?;
        held.back = 0;
        held.now().and_then(|c| c.home).ok_or_else(|| "The coach has nothing to show.".into())
    }

    /// The deck let the pages go: the newest call shows again.
    pub fn auto(&self) {
        if let Ok(mut held) = self.held.lock() {
            held.back = 0;
        }
    }

    /// The call page is on screen, so the newest thing on it has been seen, unless an older one is up.
    pub fn looked(&self) {
        if let Ok(mut held) = self.held.lock() {
            if held.back == 0 {
                held.seen = held.newest();
            }
        }
    }

    /// Switches Voxren's Live coaching over, and says what it is now.
    pub fn toggle(&self) -> Result<bool, String> {
        let on = !self.now().ok_or("Voxren isn't running.")?.on;
        let port = self.port.lock().map_err(|e| e.to_string())?.ok_or("Voxren isn't running.")?;
        let on = tauri::async_runtime::block_on(async {
            let r = client()?.post(format!("http://127.0.0.1:{port}/api/coaching/on")).json(&json!({ "on": on })).send().await.ok()?.error_for_status().ok()?;
            r.json::<Value>().await.ok()?["on"].as_bool()
        })
        .ok_or("Voxren didn't take it.")?;
        self.held.lock().map_err(|e| e.to_string())?.put(Feed { on, ..Feed::default() });
        Ok(on)
    }

    /// Empties it and says whether there was anything.
    fn clear(&self) -> bool {
        if let Ok(mut p) = self.port.lock() {
            *p = None;
        }
        self.held.lock().is_ok_and(|mut h| std::mem::take(&mut *h).feed.is_some())
    }
}

fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder().timeout(PATIENCE).no_proxy().build().ok()
}

/// The port in Voxren's launcher file.
fn port_in(text: &str) -> Option<u16> {
    serde_json::from_str::<Value>(text).ok()?["port"].as_u64()?.try_into().ok()
}

/// Where Voxren keeps that file: core/bin/coach.mjs `coachHome` in its repository.
fn launcher_file() -> Option<PathBuf> {
    let home = std::env::var_os("VOXREN_COACH_HOME").filter(|h| !h.is_empty()).map(PathBuf::from).or_else(|| Some(dirs::data_local_dir()?.join("voxren-coach")))?;
    Some(home.join("desktop-launcher.json"))
}

fn ask(client: &reqwest::Client, port: u16) -> Option<Feed> {
    tauri::async_runtime::block_on(async { client.get(format!("http://127.0.0.1:{port}/api/coaching")).send().await.ok()?.error_for_status().ok()?.json::<Feed>().await.ok() })
}

/// Stops holding one of the coach's pages. Another page someone holds stays.
fn let_go(panel: &Panel) {
    if let Ok(mut hold) = panel.hold.lock() {
        *hold = hold.filter(|p| !p.coach() && *p != Page::Chat);
    }
}

/// Follows the game for as long as the app runs.
#[cfg_attr(not(windows), allow(dead_code))]
fn follow(watch: &Watch, panel: &Panel) {
    let (Some(client), Some(file)) = (client(), launcher_file()) else { return };
    let mut missed = 0;
    loop {
        if crate::panel::program_path(GAME).is_none() {
            if watch.clear() {
                let_go(panel);
            }
            std::thread::sleep(IDLE_EVERY);
            continue;
        }
        let port = std::fs::read_to_string(&file).ok().and_then(|t| port_in(&t));
        match port.and_then(|p| ask(&client, p)) {
            Some(feed) => {
                missed = 0;
                if let Ok(mut p) = watch.port.lock() {
                    *p = port;
                }
                if let Ok(mut h) = watch.held.lock() {
                    h.put(feed);
                }
            }
            None => {
                missed += 1;
                if missed >= MISSES && watch.clear() {
                    let_go(panel);
                }
            }
        }
        std::thread::sleep(EVERY);
    }
}

pub fn start(app: &AppHandle) {
    let watch = Arc::new(Watch::default());
    app.manage(watch.clone());
    #[cfg(windows)]
    {
        let panel = app.state::<Arc<Panel>>().inner().clone();
        std::thread::spawn(move || follow(&watch, &panel));
    }
}

// ---------- pictures ----------

const RIOT: &str = "https://ddragon.leagueoflegends.com";
/// How long a patch is taken to be the newest before asking again.
const PATCH_MAX_AGE: Duration = Duration::from_secs(12 * 3600);

/// A name as it is compared: Kai'Sa and KaiSa are the same.
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// A file name fit to put in an address and on disk.
fn file_name(name: &str) -> Option<&str> {
    (!name.is_empty() && name.len() < 60 && !name.starts_with('.') && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))).then_some(name)
}

fn champion_id<'a>(champions: &'a Value, name: &str) -> Option<&'a str> {
    let name = plain(name);
    let all = champions["data"].as_object()?;
    all.values().find(|c| c["name"].as_str().is_some_and(|n| plain(n) == name)).or_else(|| all.values().find(|c| c["id"].as_str().is_some_and(|n| plain(n) == name)))?["id"].as_str().and_then(file_name)
}

/// A summoner spell's picture: the Rift's own, since other modes have a second one by the same name.
fn spell_file<'a>(spells: &'a Value, name: &str) -> Option<&'a str> {
    let all: Vec<&Value> = spells["data"].as_object()?.values().filter(|s| s["name"].as_str() == Some(name)).collect();
    let rift = all.iter().find(|s| s["modes"].as_array().is_some_and(|m| m.iter().any(|m| m == "CLASSIC")));
    rift.or(all.first())?["image"]["full"].as_str().and_then(file_name)
}

fn ability_file<'a>(champion: &'a Value, id: &str, key: &str) -> Option<&'a str> {
    let at = ["Q", "W", "E", "R"].iter().position(|k| *k == key)?;
    champion["data"][id]["spells"][at]["image"]["full"].as_str().and_then(file_name)
}

/// One of the patch's files, from disk when it was fetched before.
async fn kept(client: &reqwest::Client, dir: &Path, patch: &str, path: &str) -> Option<Vec<u8>> {
    let file = dir.join(patch).join(path.replace('/', "~"));
    if let Ok(b) = std::fs::read(&file) {
        return Some(b);
    }
    let body = crate::tarkov::fetch(client, &format!("{RIOT}/cdn/{patch}/{path}")).await?;
    let _ = std::fs::create_dir_all(dir.join(patch));
    // Written beside it first, so one cut short is never taken for the picture.
    static NTH: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let part = dir.join(patch).join(format!("part-{}", NTH.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    if let Err(e) = std::fs::write(&part, &body).and_then(|_| std::fs::rename(&part, &file)) {
        eprintln!("coach: {}: {e}", file.display());
    }
    Some(body)
}

/// The newest patch, or the last one known when Riot doesn't answer.
async fn patch(client: &reqwest::Client, dir: &Path) -> Option<String> {
    static KNOWN: Mutex<Option<(Instant, String)>> = Mutex::new(None);
    if let Some((_, p)) = KNOWN.lock().ok()?.as_ref().filter(|(at, _)| at.elapsed() < PATCH_MAX_AGE) {
        return Some(p.clone());
    }
    let file = dir.join("patch.txt");
    let newest = crate::tarkov::fetch(client, &format!("{RIOT}/api/versions.json")).await.and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok()?.into_iter().next());
    if let Some(p) = &newest {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(&file, p);
    }
    let p = newest.or_else(|| std::fs::read_to_string(&file).ok())?;
    file_name(&p)?;
    *KNOWN.lock().ok()? = Some((Instant::now(), p.clone()));
    Some(p)
}

/// "champion/Volibear", "spell/Flash", "item/3071" or "ability/Volibear/E". None for anything else,
/// so the page can't make this fetch other things.
async fn picture(client: &reqwest::Client, dir: &Path, name: &str) -> Option<Vec<u8>> {
    let patch = patch(client, dir).await?;
    let read = async |path: &str| serde_json::from_slice::<Value>(&kept(client, dir, &patch, path).await?).ok();
    let parts: Vec<&str> = name.split('/').collect();
    let path = match parts[..] {
        ["item", id] if !id.is_empty() && id.len() < 9 && id.bytes().all(|b| b.is_ascii_digit()) => format!("img/item/{id}.png"),
        ["spell", name] => format!("img/spell/{}", spell_file(&read("data/en_US/summoner.json").await?, name)?),
        ["champion", name] => format!("img/champion/{}.png", champion_id(&read("data/en_US/champion.json").await?, name)?),
        ["ability", name, key] => {
            let all = read("data/en_US/champion.json").await?;
            let id = champion_id(&all, name)?;
            format!("img/spell/{}", ability_file(&read(&format!("data/en_US/champion/{id}.json")).await?, id, key)?)
        }
        _ => return None,
    };
    kept(client, dir, &patch, &path).await
}

#[tauri::command]
pub async fn league_picture(app: AppHandle, name: String) -> Result<tauri::ipc::Response, String> {
    let client = crate::tarkov::client().ok_or("Could not fetch the picture.")?;
    picture(&client, &crate::app_dir(&app).join("league"), &name).await.map(tauri::ipc::Response::new).ok_or_else(|| "No such picture.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(sec: u32, n: u32) -> Feed {
        serde_json::from_value(json!({ "on": true, "mode": "rift", "sec": sec,
            "me": { "champion": "Riven", "level": 9, "cs": 84, "kills": 4, "deaths": 3, "assists": 1, "items": [3071], "spells": ["Flash"] },
            "foe": { "champion": "Volibear" },
            "call": { "n": n, "moment": "death", "atSec": sec, "action": format!("call {n}"), "fact": "Killed by Volibear", "about": "Volibear" },
            "plan": (0..6).map(|i| json!({ "label": "Trade", "action": i.to_string(), "art": ["spell/Flash"] })).collect::<Vec<_>>() }))
        .unwrap()
    }
    fn board(names: &[&str]) -> Feed {
        Feed { on: true, mode: Some("arena".into()), arena: Some(Board { cards: true, rows: names.iter().map(|n| Offer { name: (*n).into(), tier: "S".into(), ..Offer::default() }).collect(), ..Board::default() }), ..Feed::default() }
    }
    fn shown(h: &Held) -> String {
        h.now().unwrap().call.unwrap().action
    }

    #[test]
    fn the_newest_call_shows_until_the_player_steps_back() {
        let mut h = Held::default();
        assert_eq!(h.now(), None);
        for (sec, n) in [(100, 1), (101, 1), (200, 2), (300, 3)] {
            h.put(Feed { sec, ..feed(n * 100, n) });
        }
        assert_eq!((h.calls.len(), shown(&h)), (3, "call 3".into()));
        assert_eq!(h.press(Key::Previous, Page::Call), Some(Page::Call));
        assert_eq!(shown(&h), "call 2");
        h.put(feed(400, 4));
        assert_eq!((shown(&h), h.back), ("call 2".into(), 2), "a new call leaves it up");
        for _ in 0..9 {
            h.press(Key::Previous, Page::Call);
        }
        assert_eq!(shown(&h), "call 1");
        for _ in 0..9 {
            h.press(Key::Next, Page::Call);
        }
        assert_eq!(shown(&h), "call 4");
    }

    #[test]
    fn claude_is_told_of_the_match() {
        let mut h = Held::default();
        assert!(brief(&h).contains("Nothing"));
        h.put(feed(735, 1));
        let b = brief(&h);
        for part in ["Game clock 12:15.", "Riven level 9, 84 farm, 4/3/1", "Volibear", "last call, at 12:15: call 1", "Lane plan, Trade: 0"] {
            assert!(b.contains(part), "{part}: {b}");
        }
        h.put(board(&["Goliath"]));
        assert!(brief(&h).contains("Cards on offer") && brief(&h).contains("Goliath (S)"));
    }

    #[test]
    fn another_game_starts_afresh_and_a_missed_read_does_not() {
        let mut h = Held::default();
        h.put(feed(900, 7));
        h.put(Feed { on: true, ..Feed::default() });
        assert_eq!(h.now().unwrap().home, None);
        h.put(feed(910, 7));
        assert_eq!(h.calls.len(), 2);
        h.put(feed(20, 8));
        assert_eq!((h.calls.len(), shown(&h)), (1, "call 8".into()));
    }

    #[test]
    fn view_goes_round_what_there_is_to_show() {
        let mut h = Held::default();
        h.put(feed(100, 1));
        let mut page = Page::Net;
        let round: Vec<_> = (0..4).map(|_| { page = h.press(Key::View, page).unwrap(); page }).collect();
        assert_eq!(round, [Page::Call, Page::Plan, Page::Matchup, Page::Call]);
        h.put(Feed { foe: None, call: None, ..feed(110, 1) });
        assert_eq!(h.press(Key::View, Page::Plan), Some(Page::Call), "no lane opponent");
        let mut early = Held::default();
        early.put(Feed { call: None, ..feed(0, 0) });
        assert_eq!(early.now().unwrap().home, Some(Page::Plan), "the plan leads until the first call");
        assert_eq!(early.press(Key::Next, Page::Net), Some(Page::Plan));
        assert_eq!(early.from, 0, "the press that brought it up");
        early.press(Key::Next, Page::Plan);
        assert_eq!(early.from, 4);
        early.press(Key::Next, Page::Plan);
        assert_eq!(early.from, 0);
        early.press(Key::Previous, Page::Plan);
        assert_eq!(early.from, 4);
        let mut off = Held::default();
        off.put(Feed::default());
        assert_eq!((off.now().unwrap().home, off.press(Key::View, Page::Net), off.press(Key::Next, Page::Net)), (None, None, None));
    }

    #[test]
    fn switching_off_or_letting_go_ends_an_old_call() {
        let w = Watch::default();
        let put = |f| w.held.lock().unwrap().put(f);
        put(feed(100, 1));
        put(feed(200, 2));
        w.press(Key::Previous, Page::Call).unwrap();
        w.auto();
        assert_eq!(shown(&w.held.lock().unwrap()), "call 2");
        put(Feed::default());
        put(Feed { call: None, ..feed(900, 0) });
        assert_eq!(w.now().unwrap().home, Some(Page::Plan));
    }

    #[test]
    fn a_call_is_news_until_its_page_was_up() {
        let w = Watch::default();
        let put = |f| w.held.lock().unwrap().put(f);
        let fresh = || w.now().unwrap().fresh;
        put(feed(100, 1));
        assert!(fresh());
        w.looked();
        assert!(!fresh());
        put(feed(200, 2));
        w.press(Key::Previous, Page::Call).unwrap();
        w.looked();
        assert!(fresh(), "an older one is up");
        assert_eq!(w.newest(), Ok(Page::Call));
        w.looked();
        assert!(!fresh());
        put(board(&["Goliath", "Earthwake"]));
        assert!(fresh());
        assert_eq!(w.now().unwrap().call, None);
        assert_eq!(w.press(Key::Next, Page::Call), Ok(Page::Call));
        assert!(w.clear() && w.now().is_none() && !w.clear());
    }

    #[test]
    fn names_become_files() {
        let champions = json!({ "data": { "Kaisa": { "id": "Kaisa", "name": "Kai'Sa" }, "MonkeyKing": { "id": "MonkeyKing", "name": "Wukong" }, "Bad": { "id": "../x", "name": "Bad" } } });
        assert_eq!(champion_id(&champions, "Kai'Sa"), Some("Kaisa"));
        assert_eq!(champion_id(&champions, "Wukong"), Some("MonkeyKing"));
        assert_eq!(champion_id(&champions, "Bad"), None);
        assert_eq!(champion_id(&champions, "Nobody"), None);
        let spells = json!({ "data": { "A": { "name": "Flash", "modes": ["CHERRY"], "image": { "full": "SummonerCherryFlash.png" } }, "B": { "name": "Flash", "modes": ["CLASSIC"], "image": { "full": "SummonerFlash.png" } } } });
        assert_eq!(spell_file(&spells, "Flash"), Some("SummonerFlash.png"));
        assert_eq!(spell_file(&spells, "Fly"), None);
        let one = json!({ "data": { "Volibear": { "spells": [{}, {}, { "image": { "full": "VolibearE.png" } }] } } });
        assert_eq!(ability_file(&one, "Volibear", "E"), Some("VolibearE.png"));
        assert_eq!(ability_file(&one, "Volibear", "P"), None);
        assert_eq!(port_in(r#"{"pid":1,"port":17411,"root":"x"}"#), Some(17411));
        assert_eq!(port_in(r#"{"port":99999}"#), None);
    }

    // cargo test live_pictures -- --ignored
    #[test]
    #[ignore = "fetches pictures from Data Dragon"]
    fn live_pictures() {
        let dir = std::env::temp_dir().join(format!("rig-doctor-league-{}", std::process::id()));
        let client = crate::tarkov::client().unwrap();
        for name in ["champion/Kai'Sa", "champion/Wukong", "spell/Ignite", "item/3071", "ability/Volibear/E"] {
            let b = tauri::async_runtime::block_on(picture(&client, &dir, name));
            assert!(b.is_some_and(|b| b.starts_with(b"\x89PNG")), "{name}");
        }
        assert_eq!(tauri::async_runtime::block_on(picture(&client, &dir, "item/../x")), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
