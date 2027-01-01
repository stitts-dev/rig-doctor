//! What the deck and the mini screen show while Escape from Tarkov runs: the raid, the active quests
//! and the items they ask for.
//!
//! The raid and which quests are active come from the log files the game writes. What a quest asks
//! for comes from json.tarkov.dev, the public data behind the tarkov.dev site, fetched whole and
//! kept on disk, so no request says anything about the player. The game itself is never opened: its
//! logs say all of this, and its anti-cheat has every reason to dislike a program that looks inside.

use crate::panel::{Page, Panel};
use crate::advisor;
use crate::extracts::{merge, ways, Listed, Output, Way};
use crate::placed::{Markers, Placed};
use crate::loadout::{self, Kits, Store};
use crate::position::{self, Here};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;
#[cfg(windows)]
use tauri::Emitter;
use tauri::{AppHandle, Manager};

const GAME: &str = "EscapeFromTarkov.exe";
const DATA: &str = "https://json.tarkov.dev";
const PICTURES: &str = "https://assets.tarkov.dev";
pub(crate) const WIKI: &str = "https://escapefromtarkov.fandom.com/wiki/";
/// How often the logs are read while the game runs, and how often it is looked for while it doesn't.
const EVERY: Duration = Duration::from_secs(2);
const IDLE_EVERY: Duration = Duration::from_secs(5);
/// How long to spend on old logs each time, the first time they are gone through for markers.
const MARKERS_MOST: Duration = Duration::from_millis(300);
/// How old the kept quest data may be before it is fetched again.
const DATA_MAX_AGE: Duration = Duration::from_secs(24 * 3600);
/// No file the site has is near this big.
const FILE_MAX: u64 = 64 << 20;
/// How long to leave the site alone after a fetch that failed.
const RETRY: Duration = Duration::from_secs(300);

// ---------- maps and servers ----------

struct Map {
    /// The id quest data uses.
    id: &'static str,
    /// The names the logs use: the location's, and its map file's.
    log: &'static str,
    file: &'static str,
    name: &'static str,
    /// How long a raid lasts.
    minutes: u32,
}

const fn map(id: &'static str, log: &'static str, file: &'static str, name: &'static str, minutes: u32) -> Map {
    Map { id, log, file, name, minutes }
}

/// From json.tarkov.dev/regular/maps, which is 9 MB: too much to fetch for these few words. A map
/// file name is empty where no log has shown it yet.
const MAPS: &[Map] = &[
    map("55f2d3fd4bdc2d5f408b4567", "factory4_day", "factory_day_preset", "Factory", 20),
    map("59fc81d786f774390775787e", "factory4_night", "", "Factory", 25),
    map("56f40101d2720b2a4d8b45d6", "bigmap", "customs_preset", "Customs", 35),
    map("5704e3c2d2720bac5b8b4567", "Woods", "woods_preset", "Woods", 35),
    map("5704e4dad2720bb55b8b4567", "Lighthouse", "lighthouse_preset", "Lighthouse", 40),
    map("5704e554d2720bac5b8b456e", "Shoreline", "shoreline_preset", "Shoreline", 45),
    map("5704e5fad2720bc05b8b4567", "RezervBase", "rezerv_base_preset", "Reserve", 40),
    map("5714dbc024597771384a510d", "Interchange", "shopping_mall", "Interchange", 40),
    map("5714dc692459777137212e12", "TarkovStreets", "city_preset", "Streets", 40),
    map("5b0fc42d86f7744a585f9105", "laboratory", "laboratory_preset", "The Lab", 30),
    map("6a294a5b5eb5f9a1700417b7", "laboratory_dark", "", "The Lab", 30),
    map("653e6760052c01c1c805532f", "Sandbox", "sandbox_preset", "Ground Zero", 30),
    map("65b8d6f5cdde2479cb2a3125", "Sandbox_high", "sandbox_high_preset", "Ground Zero", 30),
    map("68236e8153654e8c1200798a", "Sandbox_start", "sandbox_start_preset", "Tutorial", 30),
    map("65cc8f81a9aac3e77d0cfd3e", "Terminal", "", "Terminal", 50),
    map("6733700029c367a3d40b02af", "Labyrinth", "", "Labyrinth", 30),
    map("69af492a4819ea4ba10a69c5", "Icebreaker", "icebreaker", "Icebreaker", 50),
    map("6abfb97d7cf98258c40ebf11", "End_of_line", "", "End of the Line", 40),
];

pub(crate) fn map_named(id: &str) -> Option<&'static str> {
    MAPS.iter().find(|m| m.id == id).map(|m| m.name)
}

const CITIES: &[(&str, &str)] = &[
    ("ASH", "Ashburn"),
    ("ATL", "Atlanta"),
    ("BOS", "Boston"),
    ("CHI", "Chicago"),
    ("DAL", "Dallas"),
    ("DEN", "Denver"),
    ("HOU", "Houston"),
    ("IST", "Istanbul"),
    ("LA", "Los Angeles"),
    ("MI", "Miami"),
    ("NYC", "New York"),
    ("PHX", "Phoenix"),
    ("SAN", "Santiago"),
    ("SEA", "Seattle"),
    ("SJC", "San Jose"),
    ("SPL", "Sao Paulo"),
    ("STL", "St. Louis"),
    ("TLV", "Tel Aviv"),
    ("TOR", "Toronto"),
    ("VAN", "Vancouver"),
    ("YUL", "Montreal"),
];

/// A server's city from its session id, "us-den01lgs028_…" or "US-DEN1G2_…". One not in the list
/// keeps its code.
fn city(sid: &str) -> Option<String> {
    let code: String = sid.split('-').nth(1)?.chars().take_while(char::is_ascii_alphabetic).collect::<String>().to_ascii_uppercase();
    if code.is_empty() {
        return None;
    }
    Some(CITIES.iter().find(|(c, _)| *c == code).map_or(code, |(_, name)| name.to_string()))
}

// ---------- reading the logs ----------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Quest {
    Started,
    Failed,
    Finished,
}

#[derive(Clone, Debug, PartialEq)]
enum Event {
    /// Which character is being played: "Regular", "PvpSeason" or "Pve".
    Mode(String),
    /// A new character was made in place of the one being played, as after a reset.
    Made,
    /// A profile was picked, which also happens on the way back from a raid.
    Profile(String),
    /// The map being loaded, by its file. The only word on the map when the raid has no server.
    Loading(String),
    /// `id` is the raid's own, the same again on a reconnect.
    Joined { id: String, profile: String, map: String, server: Option<String> },
    Began,
    Ping(f64),
    Quest(String, Quest),
    /// A server was found, seconds before the raid is joined.
    Found,
    /// Finding one was called off.
    Cancelled,
    /// How long finding one took, in seconds.
    Queued(f64),
    Sold(Sale),
    Insurance(Returned),
}

/// Something sold on the flea market, and what was paid: items by id, money being items too.
#[derive(Clone, Debug, PartialEq)]
struct Sale {
    item: String,
    count: u64,
    paid: Vec<(String, u64)>,
}

/// Insured gear a trader has sent back.
#[derive(Clone, Debug, PartialEq)]
struct Returned {
    map: String,
    items: usize,
    /// When it is thrown away, in seconds since 1970.
    until: u64,
}

/// The text after `key`, up to any of `end`.
fn after<'a>(line: &'a str, key: &str, end: &[char]) -> Option<&'a str> {
    let rest = line[line.find(key)? + key.len()..].trim_start();
    Some(rest[..rest.find(end).unwrap_or(rest.len())].trim())
}

/// The log's own time, "2026-12-26 14:43:41.362", or None for a line that continues another.
pub(crate) fn stamp(line: &str) -> Option<&str> {
    let t = line.split('|').next()?;
    (t.len() == 23 && t.as_bytes()[4] == b'-' && t.as_bytes()[10] == b' ').then_some(t)
}

fn event_in(line: &str) -> Option<Event> {
    // The game's calls to its servers. Only the answer says the character is there.
    if line.contains("|backend|") {
        return (line.contains("<--- Response") && line.contains("/client/game/profile/create")).then_some(Event::Made);
    }
    if let Some(mode) = after(line, "Session mode:", &[' ', '\r']) {
        return Some(Event::Mode(mode.into()));
    }
    if line.contains("SelectedProfile") {
        return after(line, "ProfileId:", &[' ', '\r']).map(|p| Event::Profile(p.into()));
    }
    if let Some(file) = after(line, "scene preset path:maps/", &['.', ' ']) {
        return Some(Event::Loading(file.into()));
    }
    if line.contains("profileStatus:") {
        return Some(Event::Joined {
            id: after(line, "shortId:", &[',', '\''])?.into(),
            profile: after(line, "Profileid:", &[',', '\''])?.into(),
            map: after(line, "Location:", &[',', '\''])?.into(),
            server: after(line, "Sid:", &[',', '\'']).and_then(city),
        });
    }
    if line.contains("|GameStarted:") {
        return Some(Event::Began);
    }
    // Only the header is read: what follows names the server and holds a login token.
    if line.contains("Got notification | UserMatchCreated") || line.contains("Got notification | UserConfirmed") {
        return Some(Event::Found);
    }
    if line.contains("game matching cancelled") || line.contains("Got notification | GroupMatchAbort") {
        return Some(Event::Cancelled);
    }
    if line.contains("|MatchingCompleted:") {
        return after(line, "real:", &[' ', '('])?.parse().ok().map(Event::Queued);
    }
    if line.contains("|Statistics (") {
        return after(line, "rtt:", &[',', ')'])?.parse().ok().map(Event::Ping);
    }
    None
}

/// What a chat message says. Types 10, 11 and 12 are a quest started, failed and finished, and the
/// template's first word is the quest's id. 4 is a flea market sale and 8 insurance sent back. Who
/// bought or wrote is never taken.
fn message_in(v: &Value) -> Option<Event> {
    let m = &v["message"];
    let items = || m["items"]["data"].as_array().into_iter().flatten();
    let change = match m["type"].as_u64()? {
        4 => {
            let paid = items().filter_map(|i| Some((i["_tpl"].as_str()?.to_string(), i["upd"]["StackObjectsCount"].as_u64().unwrap_or(1)))).collect();
            return Some(Event::Sold(Sale { item: m["systemData"]["soldItem"].as_str()?.into(), count: m["systemData"]["itemCount"].as_u64().unwrap_or(1), paid }));
        }
        8 => {
            let map = m["systemData"]["location"].as_str().unwrap_or_default();
            // Parts on a gun are listed too. What sits in the stash itself is one thing to collect.
            let whole = items().filter(|i| i["slotId"] == "main").count();
            let map = MAPS.iter().find(|k| k.log == map).map_or(map, |k| k.name).into();
            return Some(Event::Insurance(Returned { map, items: whole, until: m["dt"].as_u64()? + m["maxStorageTime"].as_u64()? }));
        }
        10 => Quest::Started,
        11 => Quest::Failed,
        12 => Quest::Finished,
        _ => return None,
    };
    let id = m["templateId"].as_str()?.split(' ').next()?;
    Some(Event::Quest(id.into(), change))
}

/// The events in one log file, with their times. A notification is a line that names it, then JSON
/// down to a closing brace in the first column. One still being written is left for the next read.
fn events_in(text: &str) -> Vec<(String, Event)> {
    let mut out = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some(at) = stamp(line) else { continue };
        let event = if line.contains("Got notification | ChatMessageReceived") {
            let mut json = String::new();
            for l in lines.by_ref() {
                json.push_str(l);
                json.push('\n');
                if l.trim_end() == "}" {
                    break;
                }
            }
            serde_json::from_str(&json).ok().as_ref().and_then(message_in)
        } else {
            event_in(line)
        };
        if let Some(e) = event {
            out.push((at.replace(' ', "T"), e));
        }
    }
    out
}

/// Everything one run of the game logged, in order. Its files are written side by side.
fn events_of(folder: &Path) -> Vec<(String, Event)> {
    let Ok(dir) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut files: Vec<PathBuf> = dir.flatten().map(|f| f.path()).collect();
    files.retain(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| ["application", "backend", "push-notifications", "network-connection"].iter().any(|k| n.contains(&format!(" {k}_")))));
    files.sort();
    let mut all: Vec<_> = files.iter().filter_map(|p| std::fs::read(p).ok()).flat_map(|b| events_in(&String::from_utf8_lossy(&b))).collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all
}

/// When a run began, from its folder's name: "log_2026.08.31_9-10-04_1.1.0.1.46699". The hour has no
/// leading zero, so the names themselves don't sort by time.
fn began(folder: &Path) -> Vec<u32> {
    let name = folder.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    name.split(|c: char| !c.is_ascii_digit()).filter_map(|n| n.parse().ok()).take(6).collect()
}

/// The runs of the game that left logs, oldest first.
fn runs(logs: &Path) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = std::fs::read_dir(logs).into_iter().flatten().flatten().map(|d| d.path()).filter(|p| p.is_dir()).collect();
    all.sort_by_key(|p| began(p));
    all
}

// ---------- what they add up to ----------

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Raid {
    pub map: String,
    /// How long the raid lasts. None on a map this version doesn't know.
    pub minutes: Option<u32>,
    pub server: Option<String>,
    /// A Scav joins a raid already running, so its time left isn't known.
    pub scav: bool,
    /// When it began, in this PC's own time. None while it loads.
    pub since: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Last {
    pub map: String,
    pub server: Option<String>,
    pub ping: f64,
}

/// How soon after leaving one raid joining the next can only be a transit between maps. The one in
/// the logs this was written from took 41 s. Queueing again is rarely that quick.
const TRANSIT_S: i64 = 60;

/// Seconds from one log time to a later one, if less than a day apart.
pub(crate) fn seconds(from: &str, to: &str) -> i64 {
    let day = |t: &str| t.get(11..19).map_or(0, |t| t.split(':').filter_map(|n| n.parse::<i64>().ok()).fold(0, |a, n| a * 60 + n));
    (day(to) - day(from)).rem_euclid(24 * 3600)
}

/// A raid played on a server, for the history page.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Played {
    #[serde(skip)]
    id: String,
    #[serde(skip)]
    mode: String,
    pub map: String,
    pub server: String,
    pub scav: bool,
    pub at: String,
    /// None when the log ends before the raid does.
    pub seconds: Option<i64>,
    pub ping: Option<f64>,
    pub queue: Option<f64>,
}

#[cfg(test)]
impl Played {
    pub fn for_test(map: &str, server: &str, at: &str, seconds: i64, ping: f64) -> Played {
        Played { id: String::new(), mode: String::new(), map: map.into(), server: server.into(), scav: false, at: at.into(), seconds: Some(seconds), ping: Some(ping), queue: None }
    }
}

/// Every raid in a logs folder.
#[cfg(test)]
pub fn played_in(logs: &Path) -> Vec<Played> {
    Reader::default().read(logs).played.clone()
}

/// One quest message, for one character, and when it came.
type Change = (String, Quest, String);

#[derive(Clone, Debug, Default)]
struct Log {
    mode: String,
    /// The first profile picked after the mode: the PMC. A raid as any other is a Scav's.
    pmc: Option<String>,
    loading: Option<String>,
    raid: Option<Raid>,
    /// The id of the raid last joined, and when that raid began. Kept when the game restarts, so
    /// coming back to a raid doesn't start its clock again.
    id: String,
    began: Option<(String, String)>,
    /// The raid last joined, kept for the ping that is logged as it ends.
    joined: Option<Raid>,
    last: Option<Last>,
    quests: HashMap<String, Vec<Change>>,
    /// Each character picked, and when.
    modes: Vec<(String, String)>,
    /// A server is found and the raid isn't joined yet.
    found: bool,
    queue: Option<f64>,
    /// When the last raid was left, and whether the one on now followed it without the menus.
    left: Option<String>,
    transit: bool,
    played: Vec<Played>,
    /// Each with its time and the character it was for.
    sold: Vec<(String, String, Sale)>,
    insurance: Vec<(String, String, Returned)>,
}

fn raid_on(m: Option<&Map>, name: &str, server: Option<String>, scav: bool) -> Raid {
    Raid { map: m.map_or(name, |m| m.name).into(), minutes: m.map(|m| m.minutes), server, scav, since: None }
}

impl Log {
    /// The game started again, so whatever raid was on is over, and the last one is old news.
    fn restart(&mut self) {
        (self.raid, self.joined, self.last, self.loading) = (None, None, None, None);
        (self.found, self.queue, self.left, self.transit) = (false, None, None, false);
    }

    /// The raid is over: notes when, and how long it was.
    fn leave(&mut self, at: &str) {
        if self.raid.take().is_none_or(|r| r.since.is_none()) {
            return;
        }
        self.left = Some(at.into());
        if let Some(p) = self.played.last_mut().filter(|p| p.id == self.id) {
            p.seconds = Some(seconds(&p.at, at));
        }
    }

    fn take(&mut self, at: &str, event: Event) {
        match event {
            Event::Mode(m) => {
                self.modes.push((at.into(), m.clone()));
                (self.mode, self.pmc) = (m, None);
            }
            Event::Made => {
                // Its profile id stays the same, so this is the only word on a reset.
                self.quests.remove(&self.mode);
                self.sold.retain(|(_, mode, _)| *mode != self.mode);
                self.insurance.retain(|(_, mode, _)| *mode != self.mode);
            }
            Event::Profile(p) => {
                self.pmc.get_or_insert(p);
                self.found = false;
                self.leave(at);
            }
            Event::Loading(file) => self.loading = Some(file),
            Event::Joined { id, profile, map, server } => {
                self.id = id;
                self.found = false;
                self.transit = self.left.take().is_some_and(|t| seconds(&t, at) <= TRANSIT_S);
                let scav = self.pmc.as_ref().is_some_and(|p| *p != profile);
                self.raid = Some(raid_on(MAPS.iter().find(|m| m.log == map), &map, server, scav));
                self.joined = self.raid.clone();
            }
            Event::Began => {
                if self.raid.is_none() {
                    self.id.clear();
                    // No server was named, so it is played on this PC, on the map just loaded.
                    let Some(file) = &self.loading else { return };
                    self.raid = Some(raid_on(MAPS.iter().find(|m| m.file == file), file, None, false));
                }
                if let Some(r) = &mut self.raid {
                    let began = self.began.take().filter(|(id, _)| !id.is_empty() && *id == self.id).unwrap_or((self.id.clone(), at.into()));
                    r.since = Some(began.1.clone());
                    let queue = self.queue.take();
                    // The same id again is the same raid, come back to.
                    if let Some(server) = r.server.clone().filter(|_| self.played.last().is_none_or(|p| p.id != self.id)) {
                        self.played.push(Played { id: self.id.clone(), mode: self.mode.clone(), map: r.map.clone(), server, scav: r.scav, at: began.1.clone(), seconds: None, ping: None, queue });
                    }
                    self.began = Some(began);
                }
            }
            Event::Ping(ping) => {
                if let Some(p) = self.played.last_mut().filter(|p| p.id == self.id) {
                    p.ping = Some(ping);
                }
                // The line is written as the connection closes, a few seconds before the menus load.
                self.leave(at);
                if let Some(r) = self.joined.take() {
                    self.last = Some(Last { map: r.map, server: r.server, ping });
                }
            }
            Event::Found => self.found = self.raid.is_none(),
            Event::Cancelled => self.found = false,
            Event::Queued(s) => self.queue = Some(s),
            Event::Sold(s) => self.sold.push((at.into(), self.mode.clone(), s)),
            Event::Insurance(r) => self.insurance.push((at.into(), self.mode.clone(), r)),
            Event::Quest(id, change) => self.quests.entry(self.mode.clone()).or_default().push((id, change, at.into())),
        }
    }

    /// The markers put down while a character was being played.
    fn placed(&self, mode: &str, all: &[Placed]) -> Vec<Placed> {
        let on = |p: &&Placed| self.modes.iter().rev().find(|(at, _)| *at <= p.at).is_some_and(|(_, m)| m == mode);
        all.iter().filter(on).cloned().collect()
    }

    fn run(&mut self, folder: &Path) {
        self.restart();
        for (at, e) in events_of(folder) {
            self.take(&at, e);
        }
    }
}

/// Reads the logs again and again. Every run but the newest is finished, so it is read once.
#[derive(Default)]
struct Reader {
    past: Log,
    read: Vec<PathBuf>,
}

impl Reader {
    fn read(&mut self, logs: &Path) -> Log {
        let mut all = runs(logs);
        let newest = all.pop();
        if !all.starts_with(&self.read) {
            *self = Reader::default();
        }
        for folder in all.drain(self.read.len()..) {
            self.past.run(&folder);
            self.read.push(folder);
        }
        let mut now = self.past.clone();
        if let Some(folder) = newest {
            now.run(&folder);
        }
        now
    }
}

// ---------- quests ----------

/// The public quest data for one game mode, with its words filled in.
pub(crate) struct Book {
    pub(crate) tasks: HashMap<String, Value>,
    words: HashMap<String, String>,
    items: HashMap<String, String>,
    exits: HashMap<String, Vec<Exit>>,
    /// Everything some goal has the player mark a place with.
    markers: HashSet<String>,
}

/// A way out of a raid.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Exit {
    /// What the game's logs call it.
    pub id: String,
    pub name: String,
    /// "pmc", "scav", "shared" or "transit".
    pub who: String,
    pub x: f64,
    pub z: f64,
    /// What a car takes for the ride.
    pub euros: Option<u64>,
}

/// Every map's ways out, from the site's 9 MB of map data. Kept on disk as this and no more.
fn exits_in(maps: &str, maps_en: &str) -> Option<HashMap<String, Vec<Exit>>> {
    let v: Value = serde_json::from_str(maps).ok()?;
    let words = words(maps_en)?;
    let mut out: HashMap<String, Vec<Exit>> = HashMap::new();
    for m in v["data"]["maps"].as_object()?.values() {
        let Some(name) = m["id"].as_str().and_then(map_named) else { continue };
        let all = out.entry(name.into()).or_default();
        for e in m["extracts"].as_array().into_iter().flatten() {
            let key = e["name"].as_str().unwrap_or_default();
            let (Some(x), Some(z)) = (e["position"]["x"].as_f64(), e["position"]["z"].as_f64()) else { continue };
            let exit = Exit { id: key.into(), name: words.get(key).map_or(key, String::as_str).into(), who: e["faction"].as_str().unwrap_or("shared").into(), x, z, euros: e["transferItem"]["count"].as_u64().filter(|_| e["transferItem"]["item"] == MONEY[2].0) };
            // Both versions of a map have the same ones.
            if !all.iter().any(|a| a.name == exit.name && a.who == exit.who) {
                all.push(exit);
            }
        }
        for t in m["transits"].as_array().into_iter().flatten() {
            let key = t["description"].as_str().unwrap_or_default();
            // One without a name isn't in the game's list either.
            let (Some(name), Some(x), Some(z)) = (words.get(key).filter(|n| *n != key), t["position"]["x"].as_f64(), t["position"]["z"].as_f64()) else { continue };
            if !all.iter().any(|a| a.name == *name) {
                all.push(Exit { id: key.into(), name: name.clone(), who: "transit".into(), x, z, euros: None });
            }
        }
    }
    Some(out)
}

fn words(text: &str) -> Option<HashMap<String, String>> {
    let v: Value = serde_json::from_str(text).ok()?;
    Some(v["data"].as_object()?.iter().filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_string()))).collect())
}

fn ids(v: &Value) -> impl Iterator<Item = &str> {
    v.as_array().into_iter().flatten().filter_map(Value::as_str)
}

impl Book {
    pub(crate) fn parse(tasks: &str, tasks_en: &str, items_en: &str, exits: &str) -> Option<Book> {
        let mut v: Value = serde_json::from_str(tasks).ok()?;
        let Value::Object(tasks) = v["data"]["tasks"].take() else { return None };
        let mut items = words(items_en)?;
        items.retain(|k, _| k.ends_with(" Name"));
        let goals = || tasks.values().flat_map(|t| t["objectives"].as_array().into_iter().flatten());
        let markers = goals().filter_map(|o| o["markerItem"].as_str()).map(String::from).collect();
        Some(Book { markers, tasks: tasks.into_iter().collect(), words: words(tasks_en)?, items, exits: serde_json::from_str(exits).ok()? })
    }

    pub(crate) fn say(&self, key: &Value) -> String {
        let key = key.as_str().unwrap_or_default();
        self.words.get(key).map_or(key, String::as_str).to_string()
    }

    pub(crate) fn name<'a>(&'a self, id: &'a str) -> &'a str {
        self.items.get(&format!("{id} Name")).map_or(id, String::as_str)
    }

    /// The id of a gun put together, which goes by the gun's own name.
    pub(crate) fn whole(&self, id: &str) -> Option<&str> {
        let name = format!("{} Default", self.items.get(&format!("{id} Name"))?);
        self.items.iter().find(|(_, n)| **n == name)?.0.strip_suffix(" Name")
    }

    /// The quests finished after these messages, with every one that had to be before those could start.
    fn finished(&self, changes: &[Change]) -> HashSet<&str> {
        let mut now: HashMap<&str, Quest> = HashMap::new();
        for c in changes {
            let Some((id, task)) = self.tasks.get_key_value(&c.0) else { continue };
            if c.1 == Quest::Started && now.get(id.as_str()) == Some(&Quest::Finished) && task["restartable"] != true {
                // The character was reset, as in `active`.
                now.clear();
            }
            now.insert(id, c.1);
        }
        let mut done: HashSet<&str> = now.iter().filter(|(_, state)| **state == Quest::Finished).map(|(id, _)| *id).collect();
        let mut look: Vec<&str> = now.into_keys().collect();
        while let Some(id) = look.pop() {
            for r in self.tasks[id]["taskRequirements"].as_array().into_iter().flatten().filter(|r| ids(&r["status"]).eq(["complete"])) {
                if let Some((before, _)) = r["task"].as_str().and_then(|t| self.tasks.get_key_value(t)) {
                    if done.insert(before) {
                        look.push(before);
                    }
                }
            }
        }
        done
    }

    /// What to call the things a goal accepts: the one thing's name, else the goal's own words for
    /// them, "any medicine items", else the first few by name.
    fn item_name(&self, kind: &str, text: &str, all: &[&str]) -> String {
        if let (true, "giveItem" | "findItem") = (all.len() > 1, kind) {
            let words = text.split_once(": ").map_or(text, |(_, w)| w).trim_start_matches("Hand over ").trim_start_matches("the ").replace("found in raid ", "");
            if words != "items" {
                return capital(&words);
            }
        }
        let mut names: Vec<&str> = Vec::new();
        for id in all {
            let name = self.name(id);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let more = if names.len() > 3 { " or similar" } else { "" };
        names.truncate(3);
        names.join(" / ") + more
    }

    /// Whether a goal is done by putting a marker down. Some that ask to leave a thing mean one too.
    fn marks(&self, goal: &Value) -> bool {
        goal["type"] == "mark" || (goal["type"] == "plantItem" && ids(&goal["items"]).any(|i| self.markers.contains(i)))
    }

    /// How many quests come after this one, however far down the line.
    fn leads_to(&self, id: &str) -> usize {
        let mut seen = HashSet::from([id]);
        let mut next = vec![id];
        while let Some(now) = next.pop() {
            for (after, t) in &self.tasks {
                let waits = t["taskRequirements"].as_array().into_iter().flatten().any(|r| r["task"] == now && ids(&r["status"]).any(|s| s == "complete"));
                if waits && seen.insert(after) {
                    next.push(after);
                }
            }
        }
        seen.len() - 1
    }

    /// The quests still active after these messages, oldest first, and how many more the public data
    /// doesn't have.
    fn active(&self, changes: &[Change]) -> (Vec<&Value>, usize) {
        let mut now: BTreeMap<&str, (usize, Quest)> = BTreeMap::new();
        for (i, (id, change, _)) in changes.iter().enumerate() {
            let known = self.tasks.get(id);
            let again = *change == Quest::Started && now.get(id.as_str()).is_some_and(|(_, was)| *was == Quest::Finished);
            if again && known.is_some_and(|t| t["restartable"] != true) {
                // Nothing finished starts again on the same character: it was reset, in a run whose
                // log of that is gone.
                now.clear();
            }
            now.insert(id, (i, *change));
        }
        // A quest that had to be finished before another could start is finished.
        let done: HashSet<&str> = now
            .keys()
            .filter_map(|id| self.tasks.get(*id))
            .flat_map(|t| t["taskRequirements"].as_array().into_iter().flatten())
            .filter(|r| ids(&r["status"]).eq(["complete"]))
            .filter_map(|r| r["task"].as_str())
            .collect();
        let mut left: Vec<_> = now.into_iter().filter(|(id, (_, state))| *state == Quest::Started && !done.contains(id)).collect();
        left.sort_by_key(|(_, (i, _))| *i);
        let known: Vec<&Value> = left.iter().filter_map(|(id, _)| self.tasks.get(*id)).collect();
        let unknown = left.len() - known.len();
        (known, unknown)
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Goal {
    pub quest: String,
    pub text: String,
    /// How many times, in all. The logs don't say how many of them are done.
    pub count: u64,
    /// The maps it can be done on. Empty means any.
    pub maps: Vec<String>,
    /// Where on them, when the data says.
    pub spots: Vec<Spot>,
}

/// A place on a map, in the game's own metres.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Spot {
    pub map: String,
    pub x: f64,
    pub z: f64,
}

fn spots(goal: &Value) -> Vec<Spot> {
    let list = |k: &str| goal[k].as_array().cloned().unwrap_or_default();
    let areas = list("zones").into_iter().map(|z| (z["map"].clone(), vec![z["position"].clone()]));
    let places = list("possibleLocations").into_iter().map(|p| (p["map"].clone(), p["positions"].as_array().cloned().unwrap_or_default()));
    let mut out = Vec::new();
    for (map, at) in areas.chain(places) {
        let Some(map) = map.as_str().and_then(map_named) else { continue };
        for p in at {
            let (Some(x), Some(z)) = (p["x"].as_f64(), p["z"].as_f64()) else { continue };
            let spot = Spot { map: map.into(), x, z };
            if !out.contains(&spot) {
                out.push(spot);
            }
        }
    }
    out
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    pub count: u64,
    pub found_in_raid: bool,
    pub quest: String,
    /// The first few things that count, for their pictures.
    pub ids: Vec<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Active {
    pub name: String,
    /// Its page on the wiki, for the deck's Wiki key.
    #[serde(skip)]
    pub wiki: String,
}

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Needs {
    pub quests: Vec<Active>,
    /// Active quests the public data doesn't have yet, as after a patch. Nothing else is known of them.
    pub unknown: usize,
    /// What there is to do in a raid. Handing things over happens outside one, so it isn't here.
    pub goals: Vec<Goal>,
    /// Those the logs show are done.
    pub done: Vec<Goal>,
    pub items: Vec<Item>,
    /// The raids that would move these quests the most, the next one first.
    pub plan: Vec<advisor::Step>,
    pub exits: HashMap<String, Vec<Exit>>,
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

/// The ids of the goals these markers have done. Only a marker is ever logged as it goes down, so
/// the goals that ask for one are the only ones it can be known of. A quest started again needs
/// its markers again, and one that two goals could have wanted counts for neither, as the log
/// doesn't say which the player picked.
fn done(book: &Book, changes: &[Change], placed: &[Placed]) -> HashSet<String> {
    // Each goal's quest, and when it was marked.
    let mut done: HashMap<&str, (&str, &str)> = HashMap::new();
    let forget = |done: &mut HashMap<&str, (&str, &str)>, changes: &[Change]| {
        done.retain(|_, (quest, at)| !changes.iter().any(|(id, change, when)| id == quest && *change == Quest::Started && when.as_str() > *at));
    };
    for p in placed {
        let before = &changes[..changes.partition_point(|(.., at)| *at <= p.at)];
        forget(&mut done, before);
        let mut wanted = Vec::new();
        for task in book.active(before).0 {
            for o in task["objectives"].as_array().into_iter().flatten().filter(|o| book.marks(o)) {
                let here = o["zones"].as_array().into_iter().flatten().any(|z| p.zones.iter().any(|m| z["id"] == **m));
                if let (true, Some(quest), Some(goal)) = (here, task["id"].as_str(), o["id"].as_str().filter(|g| !done.contains_key(g))) {
                    wanted.push((quest, goal, o));
                }
            }
        }
        if let [(quest, goal, o)] = wanted[..] {
            // What is to be done in one raid is undone by leaving it.
            if o["count"].as_u64().unwrap_or(1) == 1 && !book.say(&o["description"]).to_lowercase().contains("one raid") {
                done.insert(goal, (quest, &p.at));
            }
        }
    }
    forget(&mut done, changes);
    done.into_keys().map(String::from).collect()
}

/// What the active quests ask for. `done` are the goals known to be done, and `map` is the raid's
/// while one is on: what is worth most on it then comes first.
fn needs(book: &Book, changes: &[Change], done: &HashSet<String>, map: Option<&str>) -> Needs {
    let (active, unknown) = book.active(changes);
    let mut out = Needs { unknown, exits: book.exits.clone(), ..Needs::default() };
    let mut quests = Vec::new();
    for task in active {
        let quest = book.say(&task["name"]);
        out.quests.push(Active { name: quest.clone(), wiki: task["wikiLink"].as_str().unwrap_or_default().into() });
        let goals: Vec<&Value> = task["objectives"].as_array().into_iter().flatten().filter(|o| o["optional"] != true).collect();
        // The same items are often listed twice, to find and then to hand over.
        let mut work = advisor::Quest {
            name: quest.clone(),
            xp: task["experience"].as_u64().unwrap_or(0),
            leads_to: task["id"].as_str().map_or(0, |id| book.leads_to(id)),
            hands_over: goals.iter().any(|o| o["type"] == "giveItem"),
            tasks: Vec::new(),
        };
        let handed: Vec<&Value> = goals.iter().filter(|o| o["type"] == "giveItem").map(|o| &o["items"]).collect();
        for o in &goals {
            let kind = o["type"].as_str().unwrap_or_default();
            let text = book.say(&o["description"]);
            let mut maps: Vec<String> = Vec::new();
            for name in ids(&o["maps"]).filter_map(map_named) {
                if !maps.iter().any(|m| m == name) {
                    maps.push(name.into());
                }
            }
            let goal = Goal { quest: quest.clone(), text: text.clone(), count: o["count"].as_u64().unwrap_or(1), maps: maps.clone(), spots: spots(o) };
            if o["id"].as_str().is_some_and(|id| done.contains(id)) {
                out.done.push(goal);
                continue;
            }
            let all: Vec<&str> = if kind == "mark" { o["markerItem"].as_str().into_iter().collect() } else { ids(&o["items"]).collect() };
            let wanted = matches!(kind, "giveItem" | "plantItem" | "mark") || (kind == "findItem" && !handed.contains(&&o["items"]));
            if wanted && !all.is_empty() {
                let item = Item { name: book.item_name(kind, &text, &all), count: o["count"].as_u64().unwrap_or(1), found_in_raid: o["foundInRaid"] == true, quest: quest.clone(), ids: all.iter().take(4).map(|i| i.to_string()).collect() };
                // Three spots to mark are three markers, not three rows.
                match out.items.iter_mut().find(|i| i.name == item.name && i.quest == item.quest && i.found_in_raid == item.found_in_raid) {
                    Some(same) => same.count += item.count,
                    None => out.items.push(item),
                }
            }
            if matches!(kind, "giveItem" | "giveQuestItem" | "findItem" | "sellItem" | "traderLevel" | "traderStanding" | "skill" | "experience" | "taskStatus" | "globalVariable" | "dialogue") {
                continue;
            }
            // One key of each list opens it. What is planted or marked with is brought too.
            let keys = o["requiredKeys"].as_array().into_iter().flatten().filter_map(|any| ids(any).next());
            let left = all.iter().copied().take(usize::from(matches!(kind, "plantItem" | "mark")));
            work.tasks.push(advisor::Task {
                text,
                count: goal.count,
                kind: match kind {
                    "shoot" => advisor::Kind::Kill,
                    "extract" => advisor::Kind::Extract,
                    _ => advisor::Kind::Other,
                },
                maps,
                bring: keys.chain(left).map(|id| book.name(id).to_string()).collect(),
            });
            out.goals.push(goal);
        }
        quests.push(work);
    }
    out.plan = advisor::plan(&quests);
    if let Some(map) = map {
        // The goals of the map, then those for any, then the rest. Even ones stay as they were.
        let place = |g: &Goal| if g.maps.iter().any(|m| m == map) { 0 } else if g.maps.is_empty() { 1 } else { 2 };
        let mut goals: Vec<(Goal, f64)> = out.goals.into_iter().zip(advisor::values(&quests, map)).collect();
        goals.sort_by(|(a, x), (b, y)| place(a).cmp(&place(b)).then(y.total_cmp(x)));
        out.goals = goals.into_iter().map(|(g, _)| g).collect();
    }
    out
}

/// The site's name for a mode the logs name.
fn mode_path(mode: &str) -> &'static str {
    match mode {
        "PvpSeason" => "pvp-season",
        "Pve" => "pve",
        _ => "regular",
    }
}

fn fresh(file: &Path) -> bool {
    std::fs::metadata(file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age < DATA_MAX_AGE)
}

/// One file from the site, or None. Asked for packed: the map data is a tenth of its size that way.
pub(crate) async fn fetch(client: &reqwest::Client, url: &str) -> Option<Vec<u8>> {
    let r = client.get(url).header("Accept-Encoding", "gzip").send().await.ok()?.error_for_status().ok()?;
    let packed = r.headers().get("content-encoding").is_some_and(|e| e == "gzip");
    let body = r.bytes().await.ok()?;
    if !packed {
        return Some(body.to_vec());
    }
    let mut out = Vec::new();
    flate2::read::MultiGzDecoder::new(&body[..]).take(FILE_MAX).read_to_end(&mut out).ok()?;
    Some(out)
}

pub(crate) fn client() -> Option<reqwest::Client> {
    reqwest::Client::builder().timeout(Duration::from_secs(60)).build().ok()
}

/// The quest data for a mode: the kept copy while it is fresh, else a new one, else the kept copy
/// however old. Files are replaced only once all of them have arrived and make sense together.
fn book(dir: &Path, mode: &str) -> Option<Book> {
    let path = mode_path(mode);
    let names = ["tasks", "tasks_en", "items_en", "exits"];
    let files = names.map(|n| dir.join(format!("{path}-{n}.json")));
    let kept = || {
        let [a, b, c, d] = files.each_ref().map(|f| std::fs::read_to_string(f).ok());
        Book::parse(&a?, &b?, &c?, &d?)
    };
    if files.iter().all(|f| fresh(f)) {
        if let Some(b) = kept() {
            return Some(b);
        }
    }
    let fetched = tauri::async_runtime::block_on(async {
        let client = client()?;
        let mut texts = Vec::new();
        for n in ["tasks", "tasks_en", "items_en", "maps", "maps_en"] {
            texts.push(String::from_utf8(fetch(&client, &format!("{DATA}/{path}/{n}")).await?).ok()?);
        }
        let exits = exits_in(&texts[3], &texts[4])?;
        texts.truncate(3);
        texts.push(serde_json::to_string(&exits).ok()?);
        Some(texts)
    });
    let new = fetched.and_then(|t| Some((Book::parse(&t[0], &t[1], &t[2], &t[3])?, t)));
    match new {
        Some((b, texts)) => {
            let _ = std::fs::create_dir_all(dir);
            for (f, t) in files.iter().zip(texts) {
                if let Err(e) = std::fs::write(f, t) {
                    eprintln!("tarkov: {}: {e}", f.display());
                }
            }
            Some(b)
        }
        None => kept(),
    }
}

// ---------- news and history ----------

const MONEY: &[(&str, &str)] = &[("5449016a4bdc2d6f028b456f", "\u{20bd}"), ("5696686a4bdc2da3298b456a", "$"), ("569668774bdc2da2298b4568", "\u{20ac}")];

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Sold {
    pub id: String,
    pub name: String,
    pub count: u64,
    /// In words: "94,990 \u{20bd}".
    pub paid: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Insured {
    pub map: String,
    pub items: usize,
    pub until: u64,
}

/// What came in while the player was busy, newest first, until the Items key clears it.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct News {
    pub sold: Vec<Sold>,
    pub insurance: Vec<Insured>,
    /// "insurance" or "sold", when there is some the player hasn't looked at.
    pub fresh: Option<&'static str>,
}

/// How far the player has looked and cleared, as log times. Kept on disk.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
struct Marks {
    seen: String,
    cleared: String,
}

fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Sums amounts under one name.
fn add(all: &mut Vec<(String, u64)>, name: &str, n: u64) {
    match all.iter_mut().find(|(a, _)| a == name) {
        Some((_, sum)) => *sum += n,
        None => all.push((name.into(), n)),
    }
}

impl Log {
    /// The time of the newest sale or insurance return.
    fn newest(&self) -> String {
        let last = self.sold.iter().map(|(at, ..)| at).chain(self.insurance.iter().map(|(at, ..)| at)).max();
        last.cloned().unwrap_or_default()
    }

    fn news(&self, marks: &Marks, now: u64, name: impl Fn(&str) -> String) -> News {
        let mine = |at: &str, mode: &str| mode == self.mode && at > marks.cleared.as_str();
        let mut sold: Vec<(String, u64, Vec<(String, u64)>)> = Vec::new();
        for (_, _, s) in self.sold.iter().rev().filter(|(at, mode, _)| mine(at, mode)) {
            // The same thing sold in several lots is one line.
            let i = sold.iter().position(|(id, ..)| *id == s.item).unwrap_or_else(|| {
                sold.push((s.item.clone(), 0, Vec::new()));
                sold.len() - 1
            });
            sold[i].1 += s.count;
            for (id, n) in &s.paid {
                add(&mut sold[i].2, id, *n);
            }
        }
        let words = |(id, n): &(String, u64)| match MONEY.iter().find(|(m, _)| m == id) {
            Some((_, sign)) => format!("{} {sign}", grouped(*n)),
            None => format!("{n}\u{d7} {}", name(id)),
        };
        let back: Vec<_> = self.insurance.iter().rev().filter(|(at, mode, r)| mine(at, mode) && r.until > now).collect();
        let new = |at: &str| at > marks.seen.as_str();
        News {
            fresh: if back.iter().any(|(at, ..)| new(at)) {
                Some("insurance")
            } else {
                self.sold.iter().any(|(at, mode, _)| mine(at, mode) && new(at)).then_some("sold")
            },
            sold: sold.into_iter().map(|(id, count, paid)| Sold { name: name(&id), id, count, paid: paid.iter().map(words).collect::<Vec<_>>().join(", ") }).collect(),
            insurance: back.into_iter().map(|(_, _, r)| Insured { map: r.map.clone(), items: r.items, until: r.until }).collect(),
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Server {
    pub name: String,
    /// The middle one of its raids' pings: one bad raid doesn't move it.
    pub ping: f64,
    pub raids: usize,
}

/// Every raid the logs hold, summed up.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct History {
    pub raids: usize,
    pub scav: usize,
    pub seconds: i64,
    /// The middle time spent finding a server, in seconds.
    pub queue: Option<f64>,
    /// Lowest ping first.
    pub servers: Vec<Server>,
    /// Newest first.
    pub last: Vec<Played>,
}

fn middle(mut all: Vec<f64>) -> Option<f64> {
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied()
}

/// How many raids a server needs before its ping counts as usual.
const SERVER_RAIDS: usize = 3;

fn history(played: &[Played]) -> History {
    let mut pings: BTreeMap<&str, Vec<f64>> = BTreeMap::new();
    for p in played {
        if let Some(ping) = p.ping {
            pings.entry(&p.server).or_default().push(ping);
        }
    }
    let mut servers: Vec<Server> =
        pings.into_iter().filter(|(_, all)| all.len() >= SERVER_RAIDS).filter_map(|(name, all)| Some(Server { name: name.into(), raids: all.len(), ping: middle(all)? })).collect();
    servers.sort_by(|a, b| a.ping.total_cmp(&b.ping));
    servers.truncate(6);
    History {
        raids: played.len(),
        scav: played.iter().filter(|p| p.scav).count(),
        seconds: played.iter().filter_map(|p| p.seconds).sum(),
        queue: middle(played.iter().filter_map(|p| p.queue).collect()),
        servers,
        last: played.iter().rev().take(6).cloned().collect(),
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Tarkov {
    pub raid: Option<Raid>,
    pub last: Option<Last>,
    /// None until the public quest data has been read.
    pub needs: Option<Needs>,
    /// A server is found and the raid is about to load.
    pub found: bool,
    pub news: News,
    pub history: History,
    pub view: View,
    pub kits: Kits,
    /// The ways out of the raid that is on.
    pub ways: Vec<Way>,
    /// Whether they are the game's own list, and not every one there could be.
    pub listed: bool,
    /// Where the player has been in it, as far as their screenshots say. The last is the newest.
    pub trail: Vec<Here>,
}

/// One reading of the logs.
#[derive(Clone, Debug, Default)]
struct Reading {
    raid: Option<Raid>,
    last: Option<Last>,
    needs: Option<Needs>,
    found: bool,
    news: News,
    history: History,
    kits: Kits,
    ways: Vec<Way>,
    listed: bool,
    trail: Vec<Here>,
}

/// What the deck's keys have picked for the map and quest pages.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct View {
    pub map: Option<String>,
    pub quest: Option<String>,
    /// Steps through the map's floors, and through close-ups of its marks. The panel knows how many
    /// there are of each. Floors are counted from the one the player is on, or else the ground.
    pub floor: usize,
    pub zoom: usize,
    /// Whether the map shows the quests' goals. Otherwise it shows the ways out.
    pub quests: bool,
    /// The kit being looked at. None is the one to take.
    pub kit: Option<String>,
}

/// A deck key that steers the map and quest pages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Map,
    OtherMap,
    Zoom,
    /// Between the ways out and the quests.
    Layer,
    Next,
    Previous,
}

/// The item `by` steps from `now`, going round. The first, or the last, when `now` isn't there.
pub(crate) fn step(all: &[String], now: Option<&String>, by: isize) -> Option<String> {
    let n = all.len() as isize;
    let at = now.and_then(|q| all.iter().position(|a| a == q)).map_or(if by > 0 { 0 } else { n - 1 }, |i| (i as isize + by).rem_euclid(n.max(1)));
    all.get(at as usize).cloned()
}

impl Tarkov {
    fn goals(&self) -> &[Goal] {
        self.needs.as_ref().map_or(&[], |n| &n.goals)
    }

    /// The active quests with something to do on a map.
    fn quests_on(&self, map: &str) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for g in self.goals().iter().filter(|g| g.maps.iter().any(|m| m == map)) {
            if !all.contains(&g.quest) {
                all.push(g.quest.clone());
            }
        }
        all
    }

    /// Every map, the ones with the most quests first.
    fn maps(&self) -> Vec<String> {
        let mut all: Vec<String> = Vec::new();
        for m in MAPS.iter().filter(|m| m.name != "Tutorial") {
            if !all.iter().any(|a| a == m.name) {
                all.push(m.name.into());
            }
        }
        all.sort_by_key(|m| std::cmp::Reverse(self.quests_on(m).len()));
        all
    }

    /// What a key press changes, and the page it brings up. `page` is the one showing.
    fn press(&self, key: Key, page: Page) -> Option<(View, Page)> {
        let mut v = self.view.clone();
        if let (Page::Kits, Key::Next | Key::Previous) = (page, key) {
            let all: Vec<String> = self.kits.all.iter().map(|k| k.name.clone()).collect();
            v.kit = Some(step(&all, v.kit.as_ref().or(all.get(self.kits.pick)), if key == Key::Next { 1 } else { -1 })?);
            return Some((v, page));
        }
        let raid = self.raid.as_ref().map(|r| r.map.clone());
        let map = v.map.clone().or(raid).or_else(|| self.maps().into_iter().next())?;
        match key {
            Key::Map if page == Page::Map => v.floor += 1,
            Key::Map => v.floor = 0,
            Key::OtherMap => {
                (v.map, v.floor, v.zoom) = (step(&self.maps(), Some(&map), 1), 0, 0);
                return Some((v, Page::Map));
            }
            Key::Zoom => v.zoom += 1,
            // From another page it brings the map up as it was left.
            Key::Layer if page == Page::Map => (v.quests, v.zoom) = (!v.quests, 0),
            Key::Layer => {}
            Key::Next | Key::Previous => {
                let mut all = self.quests_on(&map);
                if page != Page::Map {
                    // The rest of them after the ones for this map.
                    for q in self.needs.as_ref()?.quests.iter() {
                        if !all.contains(&q.name) {
                            all.push(q.name.clone());
                        }
                    }
                }
                v.quest = Some(step(&all, v.quest.as_ref(), if key == Key::Next { 1 } else { -1 })?);
                (v.map, v.zoom, v.quests) = (Some(map), 0, true);
                return Some((v, if page == Page::Map { Page::Map } else { Page::Quest }));
            }
        }
        v.map = Some(map);
        Some((v, Page::Map))
    }

    /// The picked quest's page on the wiki.
    pub fn wiki(&self) -> Option<&str> {
        let quest = self.view.quest.as_ref()?;
        let page = &self.needs.as_ref()?.quests.iter().find(|q| q.name == *quest)?.wiki;
        page.starts_with(WIKI).then_some(page)
    }
}

/// What the deck and the mini screen read.
#[derive(Default)]
pub struct Watch {
    /// None while the game isn't running.
    now: Mutex<Option<Tarkov>>,
    /// How far the player has looked at the news.
    marks: Mutex<Option<Marks>>,
    /// Every raid in the logs, kept after the game closes.
    played: Mutex<Vec<Played>>,
    /// The list of extracts as read so far, with when its raid began.
    extracts: Mutex<Option<(String, Vec<Listed>)>>,
}

impl Watch {
    pub fn now(&self) -> Option<Tarkov> {
        self.now.lock().ok()?.clone()
    }

    pub fn played(&self) -> Vec<Played> {
        self.played.lock().map(|p| p.clone()).unwrap_or_default()
    }

    /// Reads the game's list of extracts from a screenshot the player took in the raid that began then,
    /// and logs what came of it. Says whether there is more to show.
    fn read_extracts(&self, since: &str, shot: &Path, log: &Path) -> bool {
        let read = crate::extracts::read(shot);
        let kept = matches!(&read, Ok(Some(names)) if self.keep(since, names.clone()));
        let said = match &read {
            Ok(Some(names)) => format!("read {} names, {} known", names.len(), self.extracts(Some(since)).map_or(0, |n| n.len())),
            Ok(None) => "no list in the screenshot".into(),
            Err(e) => e.clone(),
        };
        let before = std::fs::read_to_string(log).unwrap_or_default();
        let mut lines: Vec<&str> = before.lines().collect();
        lines.drain(..lines.len().saturating_sub(49));
        let line = format!("raid {since}, at {}: {said}", crate::geoip::now_secs());
        lines.push(&line);
        let _ = std::fs::write(log, lines.join("\n") + "\n");
        kept
    }

    /// Puts a reading with the ones before it in the same raid. One name alone doesn't start a list:
    /// the compass has an exit's code too, and any words after it would pass for that exit's name.
    fn keep(&self, since: &str, names: Vec<Listed>) -> bool {
        let before = self.extracts(Some(since)).unwrap_or_default();
        if before.is_empty() && names.len() < 2 {
            return false;
        }
        let Ok(mut kept) = self.extracts.lock() else { return false };
        *kept = Some((since.into(), merge(&before, names)));
        true
    }

    /// The list read for the raid that began then.
    fn extracts(&self, since: Option<&str>) -> Option<Vec<Listed>> {
        self.extracts.lock().ok()?.as_ref().filter(|(at, _)| Some(at.as_str()) == since).map(|(_, names)| names.clone())
    }

    /// Takes a deck key's press and says which page shows the result.
    pub fn press(&self, key: Key, page: Page) -> Result<Page, String> {
        let mut now = self.now.lock().map_err(|e| e.to_string())?;
        let t = now.as_mut().ok_or("Tarkov isn't running.")?;
        let (view, page) = t.press(key, page).ok_or("No quest to show.")?;
        t.view = view;
        Ok(page)
    }

    /// The Items key: what is there now has been seen, or with `clear`, dealt with.
    pub fn looked(&self, clear: bool) -> Result<(), String> {
        let mut now = self.now.lock().map_err(|e| e.to_string())?;
        let t = now.as_mut().ok_or("Tarkov isn't running.")?;
        t.news.fresh = None;
        if clear {
            t.news = News::default();
        }
        if let Some(m) = self.marks.lock().map_err(|e| e.to_string())?.as_mut() {
            m.seen = SEEN_ALL.into();
            if clear {
                m.cleared = SEEN_ALL.into();
            }
        }
        Ok(())
    }

    /// The marks, with a key press turned into the time of the newest thing it covered. The first
    /// time ever, everything already in the logs is old news. Says whether they changed.
    fn marks(&self, newest: &str) -> (Marks, bool) {
        let Ok(mut marks) = self.marks.lock() else { return (Marks::default(), false) };
        let before = marks.clone();
        let m = marks.get_or_insert_with(|| Marks { seen: SEEN_ALL.into(), cleared: SEEN_ALL.into() });
        for at in [&mut m.seen, &mut m.cleared] {
            if at == SEEN_ALL {
                *at = newest.into();
            }
        }
        (m.clone(), before.as_ref() != Some(&*m))
    }

    /// Puts new readings in, keeping what the keys picked. A new raid moves the map page to its map.
    /// Answers whether a raid just ended.
    fn put(&self, r: Reading) -> bool {
        let Reading { raid, last, needs, found, news, history, kits, ways, listed, trail } = r;
        let Ok(mut now) = self.now.lock() else { return false };
        let (mut view, before, was) = now.take().map_or_else(Default::default, |t| (t.view, t.raid, t.trail));
        let ended = raid.is_none() && before.is_some();
        if let Some(r) = raid.as_ref().filter(|r| before.as_ref().is_none_or(|b| b.map != r.map)) {
            view = View { map: Some(r.map.clone()), quest: view.quest, ..View::default() };
        } else if ended {
            // Back in the menus, the raid's map is no longer the one to look at.
            view = View { quest: view.quest, ..View::default() };
        }
        // A new screenshot brings the raid's map back to the floor the player is on.
        if trail.len() > was.len() && raid.as_ref().map(|r| &r.map) == view.map.as_ref() {
            view.floor = 0;
        }
        // A quest just handed in is no longer there to show.
        if let Some(n) = &needs {
            view.quest = view.quest.filter(|q| n.quests.iter().any(|a| a.name == *q));
        }
        *now = Some(Tarkov { raid, last, needs, found, news, history, view, kits, ways, listed, trail });
        ended
    }
}

// ---------- pictures ----------

/// Where a picture the panel asks for comes from: an item's icon or its larger picture, a drawn map, or one tile of a map
/// that exists only as tiles. None for anything else, so the page can't make this fetch other things.
fn picture_url(name: &str) -> Option<String> {
    let plain = |s: &str| !s.is_empty() && s.len() < 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let parts: Vec<&str> = name.split('/').collect();
    if !parts.iter().all(|p| plain(p)) {
        return None;
    }
    match parts[..] {
        ["icon", id] => Some(format!("{PICTURES}/{id}-icon.webp")),
        ["large", id] => Some(format!("{PICTURES}/{id}-512.webp")),
        ["map", file] => Some(format!("{PICTURES}/maps/svg/{file}.svg")),
        ["icebreaker", floor, z, x, y] => Some(format!("https://maps.tarkov.dev/icebreaker/{floor}/{z}/{x}/{y}.png")),
        [set @ ("labs_v4" | "labyrinth"), floor, z, x, y] => Some(format!("{PICTURES}/maps/{set}/{floor}/{z}/{x}/{y}.png")),
        _ => None,
    }
}

/// A picture for the panel, from the kept copy when there is one.
#[tauri::command]
pub async fn tarkov_picture(app: AppHandle, name: String) -> Result<tauri::ipc::Response, String> {
    let url = picture_url(&name).ok_or("No such picture.")?;
    let file = crate::app_dir(&app).join("tarkov").join("pictures").join(name.replace('/', "~"));
    if let Ok(kept) = std::fs::read(&file) {
        return Ok(tauri::ipc::Response::new(kept));
    }
    let body = match client() {
        Some(c) => fetch(&c, &url).await,
        None => None,
    }
    .ok_or("Could not fetch the picture.")?;
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(&file, &body) {
        eprintln!("tarkov: {}: {e}", file.display());
    }
    Ok(tauri::ipc::Response::new(body))
}

/// Stands for "everything so far" until the logs say what the newest thing is.
const SEEN_ALL: &str = "all";

// ---------- while the game runs ----------

/// Stops holding one of Tarkov's pages, and says which. Another page someone holds stays.
fn let_go(panel: &Panel) -> Option<Page> {
    let mut hold = panel.hold.lock().ok()?;
    let page = hold.filter(|p| p.tarkov())?;
    *hold = None;
    Some(page)
}

/// Follows the game for as long as the app runs.
#[cfg_attr(not(windows), allow(dead_code))]
fn follow(watch: &Arc<Watch>, store: &Store, panel: &Panel, dir: &Path, look: impl Fn()) {
    let mut reader = Reader::default();
    let mut books: HashMap<&'static str, Book> = HashMap::new();
    let mut retry: Option<std::time::Instant> = None;
    let kept = dir.join("marks.json");
    if let Ok(mut m) = watch.marks.lock() {
        *m = std::fs::read_to_string(&kept).ok().and_then(|t| serde_json::from_str(&t).ok());
    }
    // The page let go when the last raid ended, to bring back if that was only a change of map.
    let mut held: Option<Page> = None;
    let mut raiding = false;
    let folder = position::folder();
    let mut output = Output::default();
    let mut markers = Markers::load(dir.join("markers.json"));
    // How many screenshots the raid had, and whether the last of them changed the extracts.
    let (mut been, mut found) = (0, false);
    loop {
        let logs = crate::panel::program_path(GAME).and_then(|exe| Some(Path::new(&exe).parent()?.join("Logs")));
        let Some(logs) = logs else {
            let was = watch.now.lock().ok().and_then(|mut w| w.take());
            if was.is_some() {
                // Its pages are gone, so a deck key can't go on holding one.
                let_go(panel);
                // Read again next time, with that day's quest data.
                (reader, books, retry) = (Reader::default(), HashMap::new(), None);
                store.read_kits(dir);
                output = Output::default();
            }
            std::thread::sleep(IDLE_EVERY);
            continue;
        };
        let log = reader.read(&logs);
        let mode = mode_path(&log.mode);
        let all = runs(&logs);
        if let Some(run) = all.last() {
            output.follow(run);
        }
        markers.follow(&all, MARKERS_MOST);
        let since = log.raid.as_ref().and_then(|r| r.since.clone());
        // The two lines are written in the same moment, in either order.
        let granted = output.granted.as_ref().filter(|(at, _)| since.as_ref().is_some_and(|s| at >= s || seconds(at, s) < 10)).map_or(&[][..], |(_, ids)| ids);
        let list = watch.extracts(since.as_deref());
        let (marks, changed) = watch.marks(&log.newest());
        if changed {
            let _ = std::fs::create_dir_all(dir);
            if let Err(e) = serde_json::to_string(&marks).map_err(|e| e.to_string()).and_then(|t| std::fs::write(&kept, t).map_err(|e| e.to_string())) {
                eprintln!("tarkov: {}: {e}", kept.display());
            }
        }
        // Asked before the names are read, so one saved meanwhile is not missed.
        let seen = folder.as_deref().and_then(position::changed);
        let shots = since.as_deref().zip(folder.as_deref()).map_or_else(Vec::new, |(since, dir)| position::shots(dir, since));
        let trail: Vec<Here> = shots.iter().map(|(_, here)| *here).collect();
        let past = history(&log.played);
        if let Ok(mut p) = watch.played.lock().map_err(drop) {
            if p.last() != log.played.last() || p.len() != log.played.len() {
                p.clone_from(&log.played);
            }
        }
        let placed = log.placed(&log.mode, &markers.all());
        let mut show = |book: Option<&Book>| {
            let changes = log.quests.get(&log.mode).map_or(&[][..], Vec::as_slice);
            let news = log.news(&marks, crate::geoip::now_secs(), |id| book.map_or_else(|| "Item".into(), |b| b.name(id).into()));
            let ways = log.raid.as_ref().zip(book).and_then(|(r, b)| Some(ways(b.exits.get(&r.map)?, r.scav, log.mode == "PvpSeason", granted, list.as_deref()))).unwrap_or_default();
            let needs = book.map(|b| needs(b, changes, &done(b, changes, &placed), log.raid.as_ref().map(|r| r.map.as_str())));
            let on = book.map_or_else(Vec::new, |b| b.active(changes).0);
            // Between raids, the kit for the raid to play next.
            let map = log.raid.as_ref().map(|r| &r.map).or_else(|| Some(&needs.as_ref()?.plan.first()?.map));
            let kits = book.map(|b| loadout::choose(store.kits(), b, &on, map.map(String::as_str))).unwrap_or_default();
            if let Some(b) = book {
                store.put(loadout::builds(b, &on, &b.finished(changes)), dir);
            }
            if watch.put(Reading { ways, listed: list.is_some(), trail: trail.clone(), raid: log.raid.clone(), last: log.last.clone(), needs, kits, found: log.found, news, history: past.clone() }) {
                // Dead or out: the page held for the raid goes, and the menu pages take turns.
                held = let_go(panel);
            }
        };
        show(books.get(mode));
        // Before a character is picked there is no telling whose quests to show.
        if !log.mode.is_empty() && !books.contains_key(mode) && retry.is_none_or(|t| t.elapsed() >= RETRY) {
            match book(dir, &log.mode) {
                Some(b) => {
                    books.insert(mode, b);
                    show(books.get(mode));
                }
                None => retry = Some(std::time::Instant::now()),
            }
        }
        if log.raid.is_some() && !raiding && log.transit {
            // It was a transit: the same page again, now of the new map, unless another is held.
            if let (Some(page), Ok(mut hold)) = (held.take(), panel.hold.lock()) {
                hold.get_or_insert(page);
            }
        }
        if log.raid.is_some() && !raiding {
            // Nothing is built in a raid, so its page makes way for the map.
            if let Ok(mut hold) = panel.hold.lock() {
                hold.take_if(|p| *p == Page::Gunsmith);
            }
        }
        raiding = log.raid.is_some();
        if trail.len() > been || found {
            // The mini screen would ask by itself only once a second.
            look();
        }
        // The place shows first, since reading the picture takes a moment.
        let new = shots.get(been..).unwrap_or_default();
        found = since.as_deref().is_some_and(|since| new.iter().fold(false, |found, (shot, _)| watch.read_extracts(since, shot, &dir.join("extracts.log")) || found));
        been = shots.len();
        if found {
            continue;
        }
        match folder.as_deref().filter(|_| raiding) {
            Some(dir) => position::wait(dir, seen, EVERY),
            None => std::thread::sleep(EVERY),
        }
    }
}

pub fn start(app: &AppHandle) {
    let watch = Arc::new(Watch::default());
    app.manage(watch.clone());
    let store = Arc::new(Store::open(&crate::app_dir(app).join("tarkov")));
    app.manage(store.clone());
    #[cfg(windows)]
    {
        let panel = app.state::<Arc<Panel>>().inner().clone();
        let dir = crate::app_dir(app).join("tarkov");
        let app = app.clone();
        std::thread::spawn(move || follow(&watch, &store, &panel, &dir, || drop(app.emit_to(crate::panel::LABEL, crate::panel::LOOK, ()))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PMC: &str = "aaaaaaaaaaaaaaaaaaaaaaa0";
    const SCAV: &str = "aaaaaaaaaaaaaaaaaaaaaaa1";

    fn line(time: &str, text: &str) -> String {
        format!("2026-12-08 {time}.000|1.3.5.1.48982|Info|application|{text}\n")
    }
    fn joined(time: &str, profile: &str, map: &str, sid: &str) -> String {
        line(time, &format!("TRACE-NetworkGameCreate profileStatus: 'Profileid: {profile}, Status: Busy, RaidMode: Online, Ip: 192.0.2.7, Port: 17018, Location: {map}, Sid: {sid}, GameMode: deathmatch, shortId: ABC123'"))
    }
    fn picked(time: &str, profile: &str) -> String {
        line(time, &format!("CompleteSelectedProfile ProfileId:{profile} AccountId:1"))
    }
    fn message(time: &str, kind: u32, quest: &str) -> String {
        format!("2026-12-08 {time}.000|1.3.5.1.48982|Info|push-notifications|Got notification | ChatMessageReceived\n{{\n  \"type\": \"new_message\",\n  \"message\": {{\n    \"type\": {kind},\n    \"templateId\": \"{quest} description\"\n  }}\n}}\n")
    }
    fn log(text: &str) -> Log {
        let mut l = Log::default();
        for (at, e) in events_in(text) {
            l.take(&at, e);
        }
        l
    }

    #[test]
    fn a_raid_from_loading_to_the_way_out() {
        let mut text = line("19:00:00", "Session mode: Regular") + &picked("19:00:01", PMC);
        text += &joined("19:31:03", PMC, "Lighthouse", "ca-tor02lgs018_x_09.12.26_03-27-38");
        let raid = log(&text).raid.unwrap();
        assert_eq!((raid.map.as_str(), raid.minutes, raid.server.as_deref(), raid.scav, raid.since), ("Lighthouse", Some(40), Some("Toronto"), false, None));
        text += &line("19:32:10", "GameStarted:75.57(11.48) real:87.81(12.04) diff:12.23");
        assert_eq!(log(&text).raid.unwrap().since.as_deref(), Some("2026-12-08T19:32:10.000"));
        text += &line("19:42:29", "Statistics (address: 192.0.2.7:17018, rtt: 45.625, lose: 0, sent: 140621, received: 82400)");
        text += &picked("19:42:30", PMC);
        let l = log(&text);
        assert_eq!(l.raid, None);
        assert_eq!(l.last, Some(Last { map: "Lighthouse".into(), server: Some("Toronto".into()), ping: 45.625 }));
    }

    #[test]
    fn coming_back_to_a_raid_keeps_its_clock() {
        let began = |time| line(time, "GameStarted:1(1) real:1(1) diff:0");
        let sid = "us-chi01lgs018_x";
        let mut l = log(&(joined("19:31:03", PMC, "Woods", sid) + &began("19:32:10")));
        for (at, e) in events_in(&(joined("19:40:00", PMC, "Woods", sid).replace("GameCreate", "GameReconnect") + &began("19:40:20"))) {
            l.take(&at, e);
        }
        assert_eq!(l.raid.as_ref().unwrap().since.as_deref(), Some("2026-12-08T19:32:10.000"));
        l.restart();
        for (at, e) in events_in(&(joined("19:45:00", PMC, "Woods", sid) + &began("19:45:20") + &picked("20:00:00", PMC) + &joined("20:05:00", PMC, "Woods", sid).replace("ABC123", "DEF456") + &began("20:06:00"))) {
            if at.contains("19:45:20") {
                l.take(&at, e);
                assert_eq!(l.raid.as_ref().unwrap().since.as_deref(), Some("2026-12-08T19:32:10.000"), "after a crash too");
            } else {
                l.take(&at, e);
            }
        }
        assert_eq!(l.raid.unwrap().since.as_deref(), Some("2026-12-08T20:06:00.000"), "another raid has its own");
    }

    #[test]
    fn a_scav_raid_is_told_by_its_profile() {
        let start = line("19:00:00", "Session mode: Regular") + &picked("19:00:01", PMC);
        assert!(log(&(start.clone() + &joined("19:31:03", SCAV, "Woods", "us-chi01lgs018_x"))).raid.unwrap().scav);
        // A new character has a new profile. It is not the old one's Scav.
        let other = start + &line("19:20:00", "Session mode: PvpSeason") + &picked("19:20:01", "bbbbbbbbbbbbbbbbbbbbbbb0") + &joined("19:31:03", "bbbbbbbbbbbbbbbbbbbbbbb0", "Woods", "us-chi01lgs018_x");
        assert!(!log(&other).raid.unwrap().scav);
    }

    #[test]
    fn a_raid_with_no_server_goes_by_the_map_file() {
        let text = line("14:43:14", "scene preset path:maps/sandbox_start_preset.bundle rcid:Sandbox_SL.ScenesPreset.asset") + &line("14:43:41", "GameStarted:20.23(0) real:26.92(0) diff:6.69");
        let raid = log(&text).raid.unwrap();
        assert_eq!((raid.map.as_str(), raid.server), ("Tutorial", None));
    }

    #[test]
    fn an_unknown_map_and_server_keep_their_own_names() {
        let raid = log(&joined("19:31:03", PMC, "New_place", "MX-QRO1G2_x")).raid.unwrap();
        assert_eq!((raid.map.as_str(), raid.minutes, raid.server.as_deref()), ("New_place", None, Some("QRO")));
        assert_eq!(city("US-STL-SVN_x").as_deref(), Some("St. Louis"));
        assert_eq!((city("local"), city("a-1")), (None, None));
    }

    #[test]
    fn a_change_of_map_is_not_an_exit() {
        let began = |time| line(time, "GameStarted:1(1) real:1(1) diff:0");
        let left = |time| line(time, "Statistics (address: 192.0.2.7:17018, rtt: 40, lose: 0, sent: 1, received: 1)");
        let first = joined("15:50:00", PMC, "Interchange", "us-chi01_x") + &began("15:53:03") + &left("15:57:13") + &picked("15:57:35", PMC);
        let next = |time| joined(time, PMC, "RezervBase", "us-chi01_x").replace("ABC123", "DEF456");
        assert!(log(&(first.clone() + &next("15:57:54"))).transit);
        assert!(!log(&(first.clone() + &next("15:59:54"))).transit, "queued again");
        let l = log(&(first + &next("15:57:54") + &began("15:59:00") + &left("16:20:00")));
        assert_eq!(l.played.iter().map(|p| (p.map.as_str(), p.seconds)).collect::<Vec<_>>(), [("Interchange", Some(250)), ("Reserve", Some(1260))]);
        assert_eq!(seconds("2026-12-08T23:59:30.000", "2026-12-09T00:00:10.000"), 40);
    }

    #[test]
    fn a_match_is_found_until_it_is_joined_or_called_off() {
        let found = "2026-12-08 19:31:00.000|1.4|Info|push-notifications|Got notification | UserMatchCreated\n{\n  \"type\": \"userMatchCreated\"\n}\n".to_string();
        assert!(log(&found).found);
        assert!(!log(&(found.clone() + &joined("19:31:05", PMC, "Woods", "us-chi01_x"))).found);
        assert!(!log(&(found.clone() + &line("19:31:05", "Network game matching cancelled."))).found);
        assert!(!log(&(found + &picked("19:31:05", PMC))).found);
    }

    fn letter(time: &str, kind: u32, rest: &str) -> String {
        format!("2026-12-08 {time}.000|1.4|Info|push-notifications|Got notification | ChatMessageReceived\n{{\n  \"message\": {{ \"type\": {kind}, \"dt\": 1000, \"maxStorageTime\": 500, {rest} }}\n}}\n")
    }

    #[test]
    fn news_of_sales_and_insurance() {
        let sale = |time, item: &str, n: u64| letter(time, 4, &format!(r#""systemData":{{"buyerNickname":"Someone","soldItem":"{item}","itemCount":1}},"items":{{"data":[{{"_tpl":"5449016a4bdc2d6f028b456f","upd":{{"StackObjectsCount":{n}}}}}]}}"#));
        let back = letter("10:00:05", 8, r#""systemData":{"location":"TarkovStreets"},"items":{"data":[{"slotId":"main"},{"slotId":"mod_stock"},{"slotId":"main"}]}"#);
        let l = log(&(line("09:00:00", "Session mode: Regular") + &sale("10:00:01", "i1", 90_000) + &sale("10:00:02", "i2", 5) + &sale("10:00:03", "i1", 4_990) + &back));
        assert!(!format!("{l:?}").contains("Someone"), "the buyer's name is not kept");
        let name = |id: &str| format!("<{id}>");
        let all = l.news(&Marks::default(), 1400, name);
        assert_eq!(all.sold.iter().map(|s| (s.name.as_str(), s.count, s.paid.as_str())).collect::<Vec<_>>(), [("<i1>", 2, "94,990 \u{20bd}"), ("<i2>", 1, "5 \u{20bd}")]);
        assert_eq!((all.insurance.len(), all.insurance[0].map.as_str(), all.insurance[0].items, all.fresh), (1, "Streets", 2, Some("insurance")));
        assert_eq!(l.news(&Marks::default(), 1500, name).fresh, Some("sold"), "the insurance has run out");
        let seen = Marks { seen: l.newest(), cleared: String::new() };
        assert_eq!((l.news(&seen, 1400, name).fresh, l.news(&seen, 1400, name).sold.len()), (None, 2), "looked at, still listed");
        assert_eq!(l.news(&Marks { seen: l.newest(), cleared: l.newest() }, 1400, name), News::default());
        let other = Log { mode: "PvpSeason".into(), ..l };
        assert_eq!(other.news(&Marks::default(), 1400, name), News::default(), "another character's");
    }

    #[test]
    fn a_raids_extracts_add_up_and_the_next_raid_starts_over() {
        let list = |n: usize| (0..n).map(|i| Listed::for_test(&format!("Exit {}", "abcdefghijk".repeat(i + 1)))).collect::<Vec<_>>();
        let w = Watch::default();
        let known = |since: &str| w.extracts(Some(since)).map_or(0, |n| n.len());
        for (n, all) in [(1, 0), (8, 8), (11, 11), (1, 11), (11, 11)] {
            assert_eq!(w.keep("t1", list(n)), all > 0);
            assert_eq!(known("t1"), all);
        }
        assert!(w.keep("t2", list(2)));
        assert_eq!((known("t1"), known("t2")), (0, 2));
    }

    #[test]
    fn marks_start_at_now_and_follow_the_key() {
        let w = Watch::default();
        assert_eq!(w.marks("t5"), (Marks { seen: "t5".into(), cleared: "t5".into() }, true), "what was there before is old news");
        assert!(!w.marks("t6").1);
        w.put(Reading::default());
        w.looked(false).unwrap();
        assert_eq!(w.marks("t6"), (Marks { seen: "t6".into(), cleared: "t5".into() }, true));
        w.looked(true).unwrap();
        assert_eq!(w.marks("t7").0.cleared, "t7");
    }

    #[test]
    fn history_adds_up() {
        let raid = |server: &str, ping: f64, scav| Played { id: String::new(), mode: String::new(), map: "Woods".into(), server: server.into(), scav, at: String::new(), seconds: Some(600), ping: Some(ping), queue: Some(ping) };
        let h = history(&[raid("Chicago", 40.0, false), raid("Chicago", 300.0, true), raid("Chicago", 38.0, false), raid("Ashburn", 35.0, false)]);
        assert_eq!((h.raids, h.scav, h.seconds, h.queue), (4, 1, 2400, Some(40.0)));
        assert_eq!(h.servers, [Server { name: "Chicago".into(), ping: 40.0, raids: 3 }], "one raid says little about a server");
        assert_eq!(h.last[0].server, "Ashburn");
        assert_eq!(history(&[]), History::default());
    }

    #[test]
    fn half_written_and_odd_lines_are_passed_over() {
        let text = message("14:00:00", 10, "q1") + "2026-12-08 14:00:01.000|1.3|Info|push-notifications|Got notification | ChatMessageReceived\n{\n  \"message\": {";
        assert_eq!(events_in(&text), [("2026-12-08T14:00:00.000".to_string(), Event::Quest("q1".into(), Quest::Started))]);
        assert!(events_in("\u{feff}\n|||\nÑ‡Ñ‚Ð¾|x\n").is_empty());
        assert!(events_in(&message("14:00:00", 7, "q1")).is_empty(), "an ordinary message");
    }

    fn a_book() -> Book {
        let tasks = r#"{"data":{"tasks":{
            "q1":{"name":"q1 name","restartable":false,"taskRequirements":[],"objectives":[
                {"type":"visit","description":"d1","maps":["5714dbc024597771384a510d"],"zones":[{"map":"5714dbc024597771384a510d","position":{"x":1.5,"y":2,"z":-3}},{"map":"5714dbc024597771384a510d","position":{"x":1.5,"y":2,"z":-3}}]},
                {"type":"findItem","description":"d2","count":3,"foundInRaid":true,"items":["i1"]},
                {"type":"giveItem","description":"d3","count":3,"foundInRaid":true,"items":["i1"]},
                {"type":"giveItem","description":"d4","count":2,"foundInRaid":true,"items":["i1","i2"]},
                {"type":"giveItem","description":"d9","count":1,"foundInRaid":false,"items":["i1","i2"]},
                {"type":"mark","description":"d1","count":1,"markerItem":"i3","maps":["5714dbc024597771384a510d"]},
                {"type":"mark","description":"d1","count":1,"markerItem":"i3","maps":["5714dbc024597771384a510d"]},
                {"type":"visit","description":"d5","optional":true,"maps":[]}]},
            "q2":{"name":"q2 name","restartable":false,"taskRequirements":[{"task":"q1","status":["complete"]}],"objectives":[
                {"type":"shoot","description":"d6","count":10,"maps":[]},
                {"type":"extract","description":"d7","maps":["653e6760052c01c1c805532f","65b8d6f5cdde2479cb2a3125"]}]},
            "q3":{"name":"q3 name","restartable":true,"taskRequirements":[{"task":"q2","status":["active"]}],"objectives":[
                {"type":"plantItem","description":"d8","count":1,"foundInRaid":false,"items":["i2"],"maps":["5704e3c2d2720bac5b8b4567"]}]}
        }}}"#;
        let en = r#"{"data":{"q1 name":"First","q2 name":"Second","q3 name":"Third","d1":"Visit the exit","d4":"Hand over any found in raid drinks","d6":"Eliminate Scavs","d7":"Survive","d8":"Plant it","d9":"Hand over the items"}}"#;
        Book::parse(tasks, en, r#"{"data":{"i1 Name":"Salewa","i1 ShortName":"S","i2 Name":"Water","i3 Name":"Marker"}}"#, "{}").unwrap()
    }
    fn changes(all: &[(&str, Quest)]) -> Vec<Change> {
        all.iter().map(|(id, q)| (id.to_string(), *q, String::new())).collect()
    }
    /// With nothing marked and no raid on.
    fn needs(book: &Book, changes: &[Change]) -> Needs {
        super::needs(book, changes, &HashSet::new(), None)
    }
    fn active(all: &[(&str, Quest)]) -> Vec<String> {
        let b = a_book();
        b.active(&changes(all)).0.iter().map(|t| b.say(&t["name"])).collect()
    }

    #[test]
    fn active_quests() {
        use Quest::*;
        assert_eq!(active(&[("q2", Started), ("q1", Started)]), ["Second"], "its follow-up started, so First is done");
        assert_eq!(active(&[("q2", Started), ("q3", Started)]), ["Second", "Third"], "Third only needed Second active");
        assert_eq!(active(&[("q1", Started), ("q1", Failed)]), [""; 0]);
        assert_eq!(active(&[("q3", Started), ("q3", Finished), ("q3", Started)]), ["Third"], "this one repeats");
        assert_eq!(active(&[("q2", Started), ("q1", Finished), ("q1", Started)]), ["First"], "a reset character");
        assert_eq!(active(&[("unknown", Started)]), [""; 0]);
        let unknown = |all: &[(&str, Quest)]| a_book().active(&changes(all)).1;
        assert_eq!(unknown(&[("q1", Started), ("new", Started), ("new", Started), ("newer", Started)]), 2, "started again is still one");
        assert_eq!(unknown(&[("new", Started), ("newer", Started), ("new", Finished), ("newer", Failed)]), 0);
    }

    #[test]
    fn what_the_quests_ask_for() {
        let n = needs(&a_book(), &changes(&[("q1", Quest::Started), ("q3", Quest::Started)]));
        assert_eq!(n.quests.len(), 2);
        assert_eq!(n.goals[0].spots, [Spot { map: "Interchange".into(), x: 1.5, z: -3.0 }], "said twice, there once");
        assert_eq!(n.goals.iter().map(|g| (g.quest.as_str(), g.text.as_str(), g.maps.join(","))).collect::<Vec<_>>(), [("First", "Visit the exit", "Interchange".into()), ("First", "Visit the exit", "Interchange".into()), ("First", "Visit the exit", "Interchange".into()), ("Third", "Plant it", "Woods".into())]);
        assert_eq!(n.items.iter().map(|i| (i.name.as_str(), i.count, i.found_in_raid)).collect::<Vec<_>>(), [("Salewa", 3, true), ("Any drinks", 2, true), ("Salewa / Water", 1, false), ("Marker", 2, false), ("Water", 1, false)]);
        let two = needs(&a_book(), &changes(&[("q2", Quest::Started)]));
        assert_eq!((two.goals[0].count, two.goals[0].maps.len()), (10, 0), "ten, anywhere");
        assert_eq!(two.goals[1].maps, ["Ground Zero"], "both versions of a map are one map");
    }

    const WOODS: &str = "5704e3c2d2720bac5b8b4567";
    const SHORE: &str = "5704e554d2720bac5b8b456e";

    /// Quests that ask for markers: "two" for two of them, "same" for one at a place of "two"'s,
    /// "raid" in one raid, and "plant" for a marker and some water to leave.
    fn marks_book() -> Book {
        let mark = |id: &str, zone: &str, map: &str| format!(r#"{{"id":"{id}","type":"mark","description":"{id}","count":1,"markerItem":"i3","maps":["{map}"],"zones":[{{"id":"{zone}","map":"{map}","position":{{"x":1,"y":2,"z":3}}}}]}}"#);
        let plant = |id: &str, zone: &str, item: &str| format!(r#"{{"id":"{id}","type":"plantItem","description":"{id}","count":1,"items":["{item}"],"maps":["{WOODS}"],"zones":[{{"id":"{zone}"}}]}}"#);
        let quest = |id: &str, goals: &[String]| format!(r#""{id}":{{"id":"{id}","name":"{id}","restartable":false,"taskRequirements":[],"objectives":[{}]}}"#, goals.join(","));
        let all = [
            quest("two", &[mark("two-1", "z1", WOODS), mark("two-2", "z2", SHORE)]),
            quest("same", &[mark("same-1", "z1", WOODS)]),
            quest("raid", &[mark("raid-1", "z3", WOODS), mark("raid-2", "z4", WOODS)]),
            quest("plant", &[plant("plant-1", "z5", "i3"), plant("plant-2", "z6", "i2")]),
        ];
        Book::parse(&format!(r#"{{"data":{{"tasks":{{{}}}}}}}"#, all.join(",")), r#"{"data":{"raid-1":"Mark it (In one raid)"}}"#, r#"{"data":{"i2 Name":"Water","i3 Name":"Marker"}}"#, "{}").unwrap()
    }
    /// The goals done, after quests changed and markers went down, each with its hour.
    fn done_after(quests: &[(u32, &str, Quest)], marked: &[(u32, &str)]) -> Vec<String> {
        let at = |hour: &u32| format!("2026-12-08T{hour:02}:00:00.000");
        let changes: Vec<Change> = quests.iter().map(|(h, id, q)| (id.to_string(), *q, at(h))).collect();
        let placed: Vec<Placed> = marked.iter().map(|(h, z)| Placed { at: at(h), zones: vec![z.to_string()] }).collect();
        let mut all: Vec<String> = done(&marks_book(), &changes, &placed).into_iter().collect();
        all.sort();
        all
    }

    #[test]
    fn a_goal_is_done_once_its_place_is_marked() {
        use Quest::*;
        assert_eq!(done_after(&[(1, "two", Started)], &[(2, "z1")]), ["two-1"]);
        assert_eq!(done_after(&[(1, "two", Started)], &[(2, "z1"), (3, "z2")]), ["two-1", "two-2"]);
        assert_eq!(done_after(&[(1, "plant", Started)], &[(2, "z5"), (3, "z6")]), ["plant-1"], "only a marker is logged as one");
    }

    #[test]
    fn a_marker_from_before_the_quest_started_again_does_not_count() {
        use Quest::*;
        assert!(done_after(&[(2, "two", Started)], &[(1, "z1")]).is_empty());
        assert!(done_after(&[(1, "two", Started), (3, "two", Failed), (4, "two", Started)], &[(2, "z1")]).is_empty());
        assert_eq!(done_after(&[(1, "two", Started), (3, "two", Failed), (4, "two", Started)], &[(2, "z1"), (5, "z1")]), ["two-1"]);
    }

    #[test]
    fn a_marker_two_quests_could_have_wanted_counts_for_neither() {
        use Quest::*;
        assert!(done_after(&[(1, "two", Started), (1, "same", Started)], &[(2, "z1")]).is_empty());
        assert_eq!(done_after(&[(1, "two", Started), (3, "same", Started)], &[(2, "z1")]), ["two-1"], "the other came later");
        assert_eq!(done_after(&[(1, "two", Started), (3, "same", Started)], &[(2, "z1"), (4, "z1")]), ["same-1", "two-1"], "the first has its own already");
    }

    #[test]
    fn a_goal_for_one_raid_is_never_taken_as_done() {
        assert!(done_after(&[(1, "raid", Quest::Started)], &[(2, "z3")]).is_empty());
    }

    #[test]
    fn a_goal_done_leaves_the_plan_and_the_shopping() {
        let (book, all) = (marks_book(), changes(&[("two", Quest::Started)]));
        let n = super::needs(&book, &all, &HashSet::from(["two-1".to_string()]), None);
        assert_eq!(n.quests.len(), 1);
        assert_eq!(n.goals.iter().map(|g| g.text.as_str()).collect::<Vec<_>>(), ["two-2"]);
        assert_eq!(n.done.iter().map(|g| g.text.as_str()).collect::<Vec<_>>(), ["two-1"]);
        assert_eq!(n.items[0].count, 1, "one marker left to bring");
        assert_eq!(n.plan.iter().map(|s| s.map.as_str()).collect::<Vec<_>>(), ["Shoreline"]);
        let n = super::needs(&book, &all, &HashSet::from(["two-1".to_string(), "two-2".to_string()]), None);
        assert!(n.goals.is_empty() && n.plan.is_empty() && n.items.is_empty());
        assert_eq!((n.quests.len(), n.done.len()), (1, 2), "still active until it is handed in");
    }

    #[test]
    fn in_a_raid_the_goals_worth_most_there_come_first() {
        let book = a_book();
        let all = changes(&[("q2", Quest::Started), ("q3", Quest::Started)]);
        let quests = |map| super::needs(&book, &all, &HashSet::new(), map).goals.into_iter().map(|g| g.text).collect::<Vec<_>>();
        assert_eq!(quests(None), ["Eliminate Scavs", "Survive", "Plant it"], "as they were taken on");
        assert_eq!(quests(Some("Woods")), ["Plant it", "Eliminate Scavs", "Survive"], "this map, then any map, then the rest");
        assert_eq!(quests(Some("Ground Zero"))[0], "Survive");
        // Marking one spot of two is half a quest. Marking the only one finishes it.
        let all = changes(&[("two", Quest::Started), ("same", Quest::Started)]);
        let n = super::needs(&marks_book(), &all, &HashSet::new(), Some("Woods"));
        assert_eq!(n.goals.iter().map(|g| g.text.as_str()).collect::<Vec<_>>(), ["same-1", "two-1", "two-2"]);
    }

    #[test]
    fn a_marker_counts_for_the_character_that_was_on() {
        let l = log(&(line("10:00:00", "Session mode: Regular") + &line("11:00:00", "Session mode: PvpSeason") + &line("12:00:00", "Session mode: Regular")));
        let placed = ["09:00", "10:30", "11:30", "12:30"].map(|t| Placed { at: format!("2026-12-08T{t}:00.000"), zones: vec![] });
        assert_eq!(l.placed("Regular", &placed).iter().map(|p| &p.at[11..16]).collect::<Vec<_>>(), ["10:30", "12:30"]);
        assert_eq!(l.placed("PvpSeason", &placed).len(), 1);
    }

    #[test]
    fn ways_out() {
        let maps = r#"{"data":{"maps":{
            "a":{"id":"653e6760052c01c1c805532f","extracts":[{"name":"e1","faction":"pmc","transferItem":{"item":"569668774bdc2da2298b4568","count":150},"position":{"x":1,"y":0,"z":2}},{"name":"e2","faction":"scav"}],"transits":[{"description":"t1","position":{"x":3,"y":0,"z":4}},{"description":"t2","position":{"x":3,"y":0,"z":4}}]},
            "b":{"id":"65b8d6f5cdde2479cb2a3125","extracts":[{"name":"e1","faction":"pmc","position":{"x":1,"y":0,"z":2}}]},
            "c":{"id":"new","extracts":[]}}}}"#;
        let all = exits_in(maps, r#"{"data":{"e1":"Old gate","t1":"Transit to Customs"}}"#).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all["Ground Zero"], [Exit { id: "e1".into(), name: "Old gate".into(), who: "pmc".into(), x: 1.0, z: 2.0, euros: Some(150) }, Exit { id: "t1".into(), name: "Transit to Customs".into(), who: "transit".into(), x: 3.0, z: 4.0, euros: None }]);
    }

    #[test]
    fn the_raid_in_the_logs_finds_its_screenshots() {
        let text = line("19:31:00", "Session mode: Regular") + &picked("19:31:10", PMC) + &joined("19:32:00", PMC, "bigmap", "x_1") + &line("19:32:10", "GameStarted:");
        let since = log(&text).raid.unwrap().since.expect("the raid began");
        let dir = std::env::temp_dir().join(format!("rd-position-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // 19:31 and 19:33 that day, in UTC.
        for (minute, x, at) in [(31, 1, 1_796_758_260), (33, 2, 1_796_758_380)] {
            let file = std::fs::File::create(dir.join(format!("2026-12-08[19-{minute}]_{x}, 2, 3_0, 0, 0, 1_9.90 (0).png"))).unwrap();
            file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(at)).unwrap();
        }
        let trail = position::shots(&dir, &since);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(trail, [(dir.join("2026-12-08[19-33]_2, 2, 3_0, 0, 0, 1_9.90 (0).png"), Here { x: 2.0, y: 2.0, z: 3.0, turn: 0.0 })]);
    }

    #[test]
    fn a_screenshot_brings_back_the_players_floor() {
        let w = Watch::default();
        let raid = raid_on(MAPS.iter().find(|m| m.name == "Customs"), "", None, false);
        let put = |x: &[f64]| w.put(Reading { raid: Some(raid.clone()), trail: x.iter().map(|x| Here { x: *x, y: 0.0, z: 0.0, turn: 0.0 }).collect(), ..Reading::default() });
        let floor = || w.now().unwrap().view.floor;
        put(&[1.0]);
        w.press(Key::Map, Page::Map).unwrap();
        put(&[1.0]);
        assert_eq!(floor(), 1, "nothing new, so the picked floor stays");
        put(&[1.0, 2.0]);
        assert_eq!(floor(), 0);
        w.press(Key::OtherMap, Page::Map).unwrap();
        w.press(Key::Map, Page::Map).unwrap();
        put(&[1.0, 2.0, 3.0]);
        assert_eq!(floor(), 1, "another map is left alone");
        let w = Watch::default();
        let put = |x: &[f64]| w.put(Reading { raid: Some(raid.clone()), trail: x.iter().map(|x| Here { x: *x, y: 0.0, z: 0.0, turn: 0.0 }).collect(), ..Reading::default() });
        put(&[1.0]);
        w.press(Key::Map, Page::Map).unwrap();
        put(&[1.0, 1.0]);
        assert_eq!(w.now().unwrap().view.floor, 0, "one more from the same spot");
        w.press(Key::Map, Page::Map).unwrap();
        put(&[1.0]);
        assert_eq!(w.now().unwrap().view.floor, 1, "one was deleted");
    }

    #[test]
    fn keys_steer_the_map_and_quests() {
        let w = Watch::default();
        assert!(w.press(Key::Map, Page::Net).is_err(), "not running");
        let n = needs(&a_book(), &changes(&[("q1", Quest::Started), ("q3", Quest::Started)]));
        let put = |raid: Option<Raid>, needs: Needs| w.put(Reading { raid, needs: Some(needs), ..Reading::default() });
        put(None, n.clone());
        let view = || w.now().unwrap().view;
        assert_eq!(w.press(Key::Map, Page::Net), Ok(Page::Map));
        assert_eq!((view().map.as_deref(), view().floor), (Some("Woods"), 0), "a map with a quest comes first");
        w.press(Key::Map, Page::Map).unwrap();
        assert_eq!(view().floor, 1, "again is the next floor");
        w.press(Key::Layer, Page::Net).unwrap();
        assert!(!view().quests, "it brings the map up first, with the ways out");
        w.press(Key::Layer, Page::Map).unwrap();
        assert!(view().quests);
        w.press(Key::Layer, Page::Map).unwrap();
        assert!(!view().quests);
        w.press(Key::OtherMap, Page::Map).unwrap();
        assert_eq!((view().map.as_deref(), view().floor), (Some("Interchange"), 0));
        assert_eq!(w.press(Key::Next, Page::Map), Ok(Page::Map));
        assert_eq!(view().quest.as_deref(), Some("First"), "the one on this map");
        assert!(view().quests, "picking a quest shows the quests");
        assert_eq!(w.press(Key::Next, Page::Quest), Ok(Page::Quest));
        assert_eq!(view().quest.as_deref(), Some("Third"));
        w.press(Key::Previous, Page::Quest).unwrap();
        assert_eq!(view().quest.as_deref(), Some("First"));
        let raid = raid_on(MAPS.iter().find(|m| m.name == "Woods"), "", None, false);
        put(Some(raid.clone()), n);
        assert_eq!((view().map.as_deref(), view().quest.as_deref()), (Some("Woods"), Some("First")), "a raid brings its map");
        assert!(!view().quests, "and the ways out of it");
        w.press(Key::OtherMap, Page::Map).unwrap();
        put(Some(raid), needs(&a_book(), &changes(&[("q3", Quest::Started)])));
        assert_eq!((view().map.as_deref(), view().quest), (Some("Interchange"), None), "the pick stays, the finished quest goes");
        let out = || put(None, needs(&a_book(), &changes(&[("q3", Quest::Started)])));
        assert_eq!((out(), out()), (true, false), "it ends once");
        assert_eq!(view().map, None, "out of the raid, its map goes");
        w.press(Key::Map, Page::Net).unwrap();
        assert_eq!(view().map.as_deref(), Some("Woods"), "the map with quests again");
    }

    #[test]
    fn a_raid_ending_lets_go_of_its_page() {
        let panel = Panel::default();
        for (held, left) in [(Page::Map, None), (Page::Quests, None), (Page::Net, Some(Page::Net))] {
            *panel.hold.lock().unwrap() = Some(held);
            assert_eq!(let_go(&panel).is_none(), left.is_some());
            assert_eq!(*panel.hold.lock().unwrap(), left);
        }
    }

    #[test]
    fn a_quest_whose_follow_up_started_is_finished_too() {
        let b = a_book();
        let done = |all: &[(&str, Quest)]| {
            let changes = changes(all);
            let mut done: Vec<String> = b.finished(&changes).into_iter().map(String::from).collect();
            done.sort();
            done
        };
        assert!(done(&[("q1", Quest::Started)]).is_empty());
        assert_eq!(done(&[("q2", Quest::Started)]), ["q1"]);
        assert_eq!(done(&[("q1", Quest::Finished), ("q2", Quest::Finished)]), ["q1", "q2"]);
        assert!(done(&[("q1", Quest::Finished), ("q1", Quest::Started)]).is_empty(), "the character was reset");
    }

    #[test]
    fn previous_and_next_go_through_the_kits() {
        let w = Watch::default();
        let kits = {
            let kit = |name: &str| serde_json::json!({ "name": name, "role": "", "how": "", "gun": { "id": "g", "name": "G" }, "ammo": { "id": "a", "name": "A" }, "gear": [] });
            loadout::choose(serde_json::from_value(serde_json::json!([kit("A"), kit("B"), kit("C")])).unwrap(), &a_book(), &[], Some("Woods"))
        };
        let at = |by: usize| Some(kits.all[(kits.pick + by) % kits.all.len()].name.clone());
        w.put(Reading { kits: kits.clone(), ..Reading::default() });
        let view = || w.now().unwrap().view.kit;
        assert_eq!(view(), None, "the one to take");
        assert_eq!(w.press(Key::Next, Page::Kits), Ok(Page::Kits));
        assert_eq!(view(), at(1), "from the one to take");
        w.press(Key::Previous, Page::Kits).unwrap();
        assert_eq!(view(), at(0));
        w.press(Key::Previous, Page::Kits).unwrap();
        assert_eq!(view(), at(kits.all.len() - 1));
    }

    #[test]
    fn only_the_sites_pictures_can_be_asked_for() {
        assert_eq!(picture_url("icon/5991b51486f77447b112d44f").as_deref(), Some("https://assets.tarkov.dev/5991b51486f77447b112d44f-icon.webp"));
        assert_eq!(picture_url("labs_v4/1st/3/0/1").as_deref(), Some("https://assets.tarkov.dev/maps/labs_v4/1st/3/0/1.png"));
        assert_eq!(picture_url("large/584149c42459775a77263510").as_deref(), Some("https://assets.tarkov.dev/584149c42459775a77263510-512.webp"));
        for bad in ["", "large/../x", "icon/", "icon/../x", "icon/a.b", "icon/a?b", "map/a/b", "other/a", "icon/a\\b"] {
            assert_eq!(picture_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn each_character_has_its_own_quests() {
        let l = log(&(line("10:00:00", "Session mode: Regular") + &message("10:00:01", 10, "q1") + &line("11:00:00", "Session mode: PvpSeason") + &message("11:00:01", 10, "q2")));
        assert_eq!((l.quests["Regular"].len(), l.quests["PvpSeason"][0].0.as_str()), (1, "q2"));
    }

    /// The game's answer when a character has been made.
    fn made(time: &str) -> String {
        format!("2026-12-08 {time}.000|1.4|Info|backend|<--- Response HTTPS, id [45]: URL: https://gw.example/client/game/profile/create, DownloadSeconds: 2.583, responseText: \n")
    }

    #[test]
    fn a_new_character_starts_with_nothing_from_the_old_one() {
        let sale = |time: &str| letter(time, 4, r#""systemData":{"soldItem":"i1","itemCount":1},"items":{"data":[]}"#);
        let back = |time: &str| letter(time, 8, r#""systemData":{"location":"Woods"},"items":{"data":[{"slotId":"main"}]}"#);
        let old = |mode, h| line(&format!("{h}:00:00"), &format!("Session mode: {mode}")) + &message(&format!("{h}:00:01"), 10, "q1") + &sale(&format!("{h}:00:02")) + &back(&format!("{h}:00:03"));
        let before = old("Regular", "10") + &old("PvpSeason", "11");
        let l = log(&(before.clone() + &made("12:00:00")));
        assert_eq!(l.quests.keys().collect::<Vec<_>>(), ["Regular"], "only the character that was made again");
        assert_eq!((l.sold.len(), l.insurance.len()), (1, 1));
        assert_eq!((l.sold[0].1.as_str(), l.insurance[0].1.as_str()), ("Regular", "Regular"));
        let l = log(&(before.clone() + &made("12:00:00") + &message("12:05:00", 10, "q3")));
        assert_eq!(l.quests["PvpSeason"].iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), ["q3"]);
        // Asking for one, or for its name, makes none.
        for not in [made("12:00:00").replace("<--- Response", "---> Request"), made("12:00:00").replace("create", "nickname/validate")] {
            assert_eq!(log(&(before.clone() + &not)).quests["PvpSeason"].len(), 1, "{not}");
        }
    }

    #[test]
    fn a_new_character_is_read_from_its_own_file() {
        let dir = std::env::temp_dir().join(format!("rd-tarkov-made-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let put = |kind: &str, text: String| std::fs::write(dir.join(format!("log_1 {kind}_000.log")), text).unwrap();
        put("application", line("10:00:00", "Session mode: PvpSeason"));
        put("push-notifications", message("10:00:01", 10, "q1") + &message("12:05:00", 10, "q3"));
        // Nothing else in that file is taken for an event.
        put("backend", line("09:00:00", "Session mode: Regular").replace("application", "backend") + &made("12:00:00"));
        let mut l = Log::default();
        l.run(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((l.mode.as_str(), l.quests["PvpSeason"].len(), l.quests["PvpSeason"][0].0.as_str()), ("PvpSeason", 1, "q3"));
    }

    #[test]
    fn runs_sort_by_time_not_by_name() {
        let mut all = ["log_2026.08.31_18-49-02_1.1.0.1", "log_2026.08.31_9-10-04_1.1.0.1", "log_2026.12.01_0-05-00_1.3"].map(PathBuf::from);
        all.sort_by_key(|p| began(p));
        assert!(all[0].ends_with("log_2026.08.31_9-10-04_1.1.0.1") && all[2].ends_with("log_2026.12.01_0-05-00_1.3"));
    }

    #[test]
    fn finished_runs_are_read_once_and_the_newest_every_time() {
        let dir = std::env::temp_dir().join(format!("rd-tarkov-{}", std::process::id()));
        let put = |run: &str, text: &str| {
            std::fs::create_dir_all(dir.join(run)).unwrap();
            std::fs::write(dir.join(run).join(format!("{run} application_000.log")), text).unwrap();
        };
        put("log_1", &(line("10:00:00", "Session mode: Regular") + &joined("10:01:00", PMC, "Woods", "us-chi01_x")));
        let mut r = Reader::default();
        assert!(r.read(&dir).raid.is_some());
        put("log_2", "");
        let l = r.read(&dir);
        assert_eq!((l.raid, l.last, l.mode.as_str()), (None, None, "Regular"), "a restart ends the raid");
        put("log_2", &joined("11:01:00", PMC, "bigmap", "us-chi01_x"));
        assert_eq!(r.read(&dir).raid.unwrap().map, "Customs");
        assert_eq!(r.read.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Prints what this PC's own logs add up to: `RIG_DOCTOR_TARKOV_LOGS=<folder> cargo test real_logs -- --ignored --nocapture`.
    #[test]
    #[ignore = "reads this PC's Tarkov logs and fetches the public quest data"]
    fn real_logs() {
        let logs = PathBuf::from(std::env::var("RIG_DOCTOR_TARKOV_LOGS").expect("RIG_DOCTOR_TARKOV_LOGS"));
        let t = std::time::Instant::now();
        let mut r = Reader::default();
        let log = r.read(&logs);
        println!("{} runs in {:?}", r.read.len() + 1, t.elapsed());
        let t = std::time::Instant::now();
        r.read(&logs);
        println!("again in {:?}", t.elapsed());
        println!("HISTORY {}", serde_json::to_string(&history(&log.played)).unwrap());
        println!("NEWS {}", serde_json::to_string(&Log { mode: "Regular".into(), ..log.clone() }.news(&Marks::default(), 0, |id| id.into())).unwrap());
        let mut each = Log::default();
        for folder in runs(&logs) {
            each.restart();
            for (at, e) in events_of(&folder) {
                let joined = matches!(e, Event::Joined { .. });
                each.take(&at, e);
                if joined && each.transit {
                    println!("transit at {at} to {}", each.raid.as_ref().unwrap().map);
                }
            }
        }
        println!("mode {} raid {:?} last {:?}", log.mode, log.raid, log.last);
        let dir = std::env::temp_dir().join("rd-tarkov-book");
        let t = std::time::Instant::now();
        let mut markers = Markers::default();
        markers.follow(&runs(&logs), Duration::MAX);
        println!("{} markers in {:?}", markers.all().len(), t.elapsed());
        for (mode, changes) in &log.quests {
            let book = book(&dir, mode).expect("quest data");
            let done = done(&book, changes, &log.placed(mode, &markers.all()));
            println!("{mode}: {}", serde_json::to_string(&super::needs(&book, changes, &done, None)).unwrap());
            // Every goal to mark of a quest that was finished should have been seen done before that.
            for (i, (id, _, at)) in changes.iter().enumerate().filter(|(_, c)| c.1 == Quest::Finished) {
                let goals = book.tasks.get(id).and_then(|t| t["objectives"].as_array()).into_iter().flatten();
                let asked: Vec<&str> = goals.filter(|o| o["optional"] != true && book.marks(o)).filter_map(|o| o["id"].as_str()).collect();
                let before: Vec<Placed> = log.placed(mode, &markers.all()).into_iter().filter(|p| p.at < *at).collect();
                let seen = super::done(&book, &changes[..i], &before);
                if !asked.is_empty() {
                    println!("{at} {} finished, {} of {} marks seen", book.say(&book.tasks[id]["name"]), asked.iter().filter(|g| seen.contains(**g)).count(), asked.len());
                }
            }
        }
    }
}
