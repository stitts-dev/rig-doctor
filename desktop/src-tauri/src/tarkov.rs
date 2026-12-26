//! What the deck and the mini screen show while Escape from Tarkov runs: the raid, the active quests
//! and the items they ask for.
//!
//! The raid and which quests are active come from the log files the game writes. What a quest asks
//! for comes from json.tarkov.dev, the public data behind the tarkov.dev site, fetched whole and
//! kept on disk, so no request says anything about the player. The game itself is never opened: its
//! logs say all of this, and its anti-cheat has every reason to dislike a program that looks inside.

use crate::panel::{Page, Panel};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Manager};

const GAME: &str = "EscapeFromTarkov.exe";
const DATA: &str = "https://json.tarkov.dev";
const PICTURES: &str = "https://assets.tarkov.dev";
const WIKI: &str = "https://escapefromtarkov.fandom.com/wiki/";
/// How often the logs are read while the game runs, and how often it is looked for while it doesn't.
const EVERY: Duration = Duration::from_secs(2);
const IDLE_EVERY: Duration = Duration::from_secs(5);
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

fn map_named(id: &str) -> Option<&'static str> {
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
    /// A profile was picked, which also happens on the way back from a raid.
    Profile(String),
    /// The map being loaded, by its file. The only word on the map when the raid has no server.
    Loading(String),
    /// `id` is the raid's own, the same again on a reconnect.
    Joined { id: String, profile: String, map: String, server: Option<String> },
    Began,
    Ping(f64),
    Quest(String, Quest),
}

/// The text after `key`, up to any of `end`.
fn after<'a>(line: &'a str, key: &str, end: &[char]) -> Option<&'a str> {
    let rest = line[line.find(key)? + key.len()..].trim_start();
    Some(rest[..rest.find(end).unwrap_or(rest.len())].trim())
}

/// The log's own time, "2026-12-26 14:43:41.362", or None for a line that continues another.
fn stamp(line: &str) -> Option<&str> {
    let t = line.split('|').next()?;
    (t.len() == 23 && t.as_bytes()[4] == b'-' && t.as_bytes()[10] == b' ').then_some(t)
}

fn event_in(line: &str) -> Option<Event> {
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
    if line.contains("|Statistics (") {
        return after(line, "rtt:", &[',', ')'])?.parse().ok().map(Event::Ping);
    }
    None
}

/// What a chat message from a trader says about a quest. Types 10, 11 and 12 are a quest started,
/// failed and finished, and the template's first word is the quest's id.
fn quest_in(message: &Value) -> Option<Event> {
    let change = match message["message"]["type"].as_u64()? {
        10 => Quest::Started,
        11 => Quest::Failed,
        12 => Quest::Finished,
        _ => return None,
    };
    let id = message["message"]["templateId"].as_str()?.split(' ').next()?;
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
            serde_json::from_str(&json).ok().as_ref().and_then(quest_in)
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
    files.retain(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| ["application", "push-notifications", "network-connection"].iter().any(|k| n.contains(&format!(" {k}_")))));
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

/// One quest message, for one character.
type Change = (String, Quest);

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
}

fn raid_on(m: Option<&Map>, name: &str, server: Option<String>, scav: bool) -> Raid {
    Raid { map: m.map_or(name, |m| m.name).into(), minutes: m.map(|m| m.minutes), server, scav, since: None }
}

impl Log {
    /// The game started again, so whatever raid was on is over, and the last one is old news.
    fn restart(&mut self) {
        (self.raid, self.joined, self.last, self.loading) = (None, None, None, None);
    }

    fn take(&mut self, at: &str, event: Event) {
        match event {
            Event::Mode(m) => (self.mode, self.pmc) = (m, None),
            Event::Profile(p) => {
                self.pmc.get_or_insert(p);
                self.raid = None;
            }
            Event::Loading(file) => self.loading = Some(file),
            Event::Joined { id, profile, map, server } => {
                self.id = id;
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
                    self.began = Some(began);
                }
            }
            Event::Ping(ping) => {
                if let Some(r) = self.joined.take() {
                    self.last = Some(Last { map: r.map, server: r.server, ping });
                }
            }
            Event::Quest(id, change) => self.quests.entry(self.mode.clone()).or_default().push((id, change)),
        }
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
struct Book {
    tasks: HashMap<String, Value>,
    words: HashMap<String, String>,
    items: HashMap<String, String>,
    exits: HashMap<String, Vec<Exit>>,
}

/// A way out of a raid.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Exit {
    name: String,
    /// "pmc", "scav" or "shared".
    who: String,
    x: f64,
    z: f64,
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
            let exit = Exit { name: words.get(key).map_or(key, String::as_str).into(), who: e["faction"].as_str().unwrap_or("shared").into(), x, z };
            // Both versions of a map have the same ones.
            if !all.iter().any(|a| a.name == exit.name && a.who == exit.who) {
                all.push(exit);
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
    fn parse(tasks: &str, tasks_en: &str, items_en: &str, exits: &str) -> Option<Book> {
        let mut v: Value = serde_json::from_str(tasks).ok()?;
        let Value::Object(tasks) = v["data"]["tasks"].take() else { return None };
        let mut items = words(items_en)?;
        items.retain(|k, _| k.ends_with(" Name"));
        Some(Book { tasks: tasks.into_iter().collect(), words: words(tasks_en)?, items, exits: serde_json::from_str(exits).ok()? })
    }

    fn say(&self, key: &Value) -> String {
        let key = key.as_str().unwrap_or_default();
        self.words.get(key).map_or(key, String::as_str).to_string()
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
            let name = self.items.get(&format!("{id} Name")).map_or(*id, String::as_str);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let more = if names.len() > 3 { " or similar" } else { "" };
        names.truncate(3);
        names.join(" / ") + more
    }

    /// The quests still active after these messages, oldest first.
    fn active(&self, changes: &[Change]) -> Vec<&Value> {
        let mut now: BTreeMap<&str, (usize, Quest)> = BTreeMap::new();
        for (i, (id, change)) in changes.iter().enumerate() {
            let known = self.tasks.get(id);
            let again = *change == Quest::Started && now.get(id.as_str()).is_some_and(|(_, was)| *was == Quest::Finished);
            if again && known.is_some_and(|t| t["restartable"] != true) {
                // Nothing finished starts again on the same character: it was reset.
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
        left.into_iter().filter_map(|(id, _)| self.tasks.get(id)).collect()
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Goal {
    pub quest: String,
    pub text: String,
    /// How many times, in all. The logs don't say how many are done.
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
    /// What there is to do in a raid. Handing things over happens outside one, so it isn't here.
    pub goals: Vec<Goal>,
    pub items: Vec<Item>,
    pub exits: HashMap<String, Vec<Exit>>,
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn needs(book: &Book, changes: &[Change]) -> Needs {
    let active = book.active(changes);
    let mut out = Needs { exits: book.exits.clone(), ..Needs::default() };
    for task in active {
        let quest = book.say(&task["name"]);
        out.quests.push(Active { name: quest.clone(), wiki: task["wikiLink"].as_str().unwrap_or_default().into() });
        let goals: Vec<&Value> = task["objectives"].as_array().into_iter().flatten().filter(|o| o["optional"] != true).collect();
        // The same items are often listed twice, to find and then to hand over.
        let handed: Vec<&Value> = goals.iter().filter(|o| o["type"] == "giveItem").map(|o| &o["items"]).collect();
        for o in &goals {
            let kind = o["type"].as_str().unwrap_or_default();
            let text = book.say(&o["description"]);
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
            let mut maps: Vec<String> = Vec::new();
            for name in ids(&o["maps"]).filter_map(map_named) {
                if !maps.iter().any(|m| m == name) {
                    maps.push(name.into());
                }
            }
            out.goals.push(Goal { quest: quest.clone(), text, count: o["count"].as_u64().unwrap_or(1), maps, spots: spots(o) });
        }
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
async fn fetch(client: &reqwest::Client, url: &str) -> Option<Vec<u8>> {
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

fn client() -> Option<reqwest::Client> {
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

// ---------- while the game runs ----------

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Tarkov {
    pub raid: Option<Raid>,
    pub last: Option<Last>,
    /// None until the public quest data has been read.
    pub needs: Option<Needs>,
    pub view: View,
}

/// What the deck's keys have picked for the map and quest pages.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct View {
    pub map: Option<String>,
    pub quest: Option<String>,
    /// Steps through the map's floors, and through close-ups of its marks. The panel knows how many
    /// there are of each.
    pub floor: usize,
    pub zoom: usize,
}

/// A deck key that steers the map and quest pages.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Map,
    OtherMap,
    Zoom,
    Next,
    Previous,
}

/// The item `by` steps from `now`, going round. The first, or the last, when `now` isn't there.
fn step(all: &[String], now: Option<&String>, by: isize) -> Option<String> {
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
                (v.map, v.zoom) = (Some(map), 0);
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

/// What the deck and the mini screen read. None while the game isn't running.
#[derive(Default)]
pub struct Watch(Mutex<Option<Tarkov>>);

impl Watch {
    pub fn now(&self) -> Option<Tarkov> {
        self.0.lock().ok()?.clone()
    }

    /// Takes a deck key's press and says which page shows the result.
    pub fn press(&self, key: Key, page: Page) -> Result<Page, String> {
        let mut now = self.0.lock().map_err(|e| e.to_string())?;
        let t = now.as_mut().ok_or("Tarkov isn't running.")?;
        let (view, page) = t.press(key, page).ok_or("No quest to show.")?;
        t.view = view;
        Ok(page)
    }

    /// Puts new readings in, keeping what the keys picked. A new raid moves the map page to its map.
    /// Answers whether a raid just ended.
    fn put(&self, raid: Option<Raid>, last: Option<Last>, needs: Option<Needs>) -> bool {
        let Ok(mut now) = self.0.lock() else { return false };
        let (mut view, before) = now.take().map_or_else(Default::default, |t| (t.view, t.raid));
        let ended = raid.is_none() && before.is_some();
        if let Some(r) = raid.as_ref().filter(|r| before.as_ref().is_none_or(|b| b.map != r.map)) {
            view = View { map: Some(r.map.clone()), quest: view.quest, ..View::default() };
        } else if ended {
            // Back in the menus, the raid's map is no longer the one to look at.
            view = View { quest: view.quest, ..View::default() };
        }
        // A quest just handed in is no longer there to show.
        if let Some(n) = &needs {
            view.quest = view.quest.filter(|q| n.quests.iter().any(|a| a.name == *q));
        }
        *now = Some(Tarkov { raid, last, needs, view });
        ended
    }
}

// ---------- pictures ----------

/// Where a picture the panel asks for comes from: an item's icon, a drawn map, or one tile of a map
/// that exists only as tiles. None for anything else, so the page can't make this fetch other things.
fn picture_url(name: &str) -> Option<String> {
    let plain = |s: &str| !s.is_empty() && s.len() < 40 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let parts: Vec<&str> = name.split('/').collect();
    if !parts.iter().all(|p| plain(p)) {
        return None;
    }
    match parts[..] {
        ["icon", id] => Some(format!("{PICTURES}/{id}-icon.webp")),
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

/// Stops holding one of Tarkov's pages. Another page someone holds stays.
fn let_go(panel: &Panel) {
    if let Ok(mut hold) = panel.hold.lock() {
        *hold = hold.filter(|p| !p.tarkov());
    }
}

/// Follows the game for as long as the app runs.
#[cfg_attr(not(windows), allow(dead_code))]
fn follow(watch: &Watch, panel: &Panel, dir: &Path) {
    let mut reader = Reader::default();
    let mut books: HashMap<&'static str, Book> = HashMap::new();
    let mut retry: Option<std::time::Instant> = None;
    loop {
        let logs = crate::panel::program_path(GAME).and_then(|exe| Some(Path::new(&exe).parent()?.join("Logs")));
        let Some(logs) = logs else {
            let was = watch.0.lock().ok().and_then(|mut w| w.take());
            if was.is_some() {
                // Its pages are gone, so a deck key can't go on holding one.
                let_go(panel);
                // Read again next time, with that day's quest data.
                (reader, books, retry) = (Reader::default(), HashMap::new(), None);
            }
            std::thread::sleep(IDLE_EVERY);
            continue;
        };
        let log = reader.read(&logs);
        let mode = mode_path(&log.mode);
        let show = |book: Option<&Book>| {
            let changes = log.quests.get(&log.mode).map_or(&[][..], Vec::as_slice);
            if watch.put(log.raid.clone(), log.last.clone(), book.map(|b| needs(b, changes))) {
                // Dead or out: the page held for the raid goes, and the menu pages take turns.
                let_go(panel);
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
        std::thread::sleep(EVERY);
    }
}

pub fn start(app: &AppHandle) {
    let watch = Arc::new(Watch::default());
    app.manage(watch.clone());
    #[cfg(windows)]
    {
        let panel = app.state::<Arc<Panel>>().inner().clone();
        let dir = crate::app_dir(app).join("tarkov");
        std::thread::spawn(move || follow(&watch, &panel, &dir));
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
        all.iter().map(|(id, q)| (id.to_string(), *q)).collect()
    }
    fn active(all: &[(&str, Quest)]) -> Vec<String> {
        let b = a_book();
        b.active(&changes(all)).iter().map(|t| b.say(&t["name"])).collect()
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

    #[test]
    fn ways_out() {
        let maps = r#"{"data":{"maps":{
            "a":{"id":"653e6760052c01c1c805532f","extracts":[{"name":"e1","faction":"pmc","position":{"x":1,"y":0,"z":2}},{"name":"e2","faction":"scav"}]},
            "b":{"id":"65b8d6f5cdde2479cb2a3125","extracts":[{"name":"e1","faction":"pmc","position":{"x":1,"y":0,"z":2}}]},
            "c":{"id":"new","extracts":[]}}}}"#;
        let all = exits_in(maps, r#"{"data":{"e1":"Old gate"}}"#).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all["Ground Zero"], [Exit { name: "Old gate".into(), who: "pmc".into(), x: 1.0, z: 2.0 }]);
    }

    #[test]
    fn keys_steer_the_map_and_quests() {
        let w = Watch::default();
        assert!(w.press(Key::Map, Page::Net).is_err(), "not running");
        let n = needs(&a_book(), &changes(&[("q1", Quest::Started), ("q3", Quest::Started)]));
        w.put(None, None, Some(n.clone()));
        let view = || w.now().unwrap().view;
        assert_eq!(w.press(Key::Map, Page::Net), Ok(Page::Map));
        assert_eq!((view().map.as_deref(), view().floor), (Some("Woods"), 0), "a map with a quest comes first");
        w.press(Key::Map, Page::Map).unwrap();
        assert_eq!(view().floor, 1, "again is the next floor");
        w.press(Key::OtherMap, Page::Map).unwrap();
        assert_eq!((view().map.as_deref(), view().floor), (Some("Interchange"), 0));
        assert_eq!(w.press(Key::Next, Page::Map), Ok(Page::Map));
        assert_eq!(view().quest.as_deref(), Some("First"), "the one on this map");
        assert_eq!(w.press(Key::Next, Page::Quest), Ok(Page::Quest));
        assert_eq!(view().quest.as_deref(), Some("Third"));
        w.press(Key::Previous, Page::Quest).unwrap();
        assert_eq!(view().quest.as_deref(), Some("First"));
        let raid = raid_on(MAPS.iter().find(|m| m.name == "Woods"), "", None, false);
        w.put(Some(raid.clone()), None, Some(n));
        assert_eq!((view().map.as_deref(), view().quest.as_deref()), (Some("Woods"), Some("First")), "a raid brings its map");
        w.press(Key::OtherMap, Page::Map).unwrap();
        w.put(Some(raid), None, Some(needs(&a_book(), &changes(&[("q3", Quest::Started)]))));
        assert_eq!((view().map.as_deref(), view().quest), (Some("Interchange"), None), "the pick stays, the finished quest goes");
        let out = || w.put(None, None, Some(needs(&a_book(), &changes(&[("q3", Quest::Started)]))));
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
            let_go(&panel);
            assert_eq!(*panel.hold.lock().unwrap(), left);
        }
    }

    #[test]
    fn only_the_sites_pictures_can_be_asked_for() {
        assert_eq!(picture_url("icon/5991b51486f77447b112d44f").as_deref(), Some("https://assets.tarkov.dev/5991b51486f77447b112d44f-icon.webp"));
        assert_eq!(picture_url("labs_v4/1st/3/0/1").as_deref(), Some("https://assets.tarkov.dev/maps/labs_v4/1st/3/0/1.png"));
        for bad in ["", "icon/", "icon/../x", "icon/a.b", "icon/a?b", "map/a/b", "other/a", "icon/a\\b"] {
            assert_eq!(picture_url(bad), None, "{bad}");
        }
    }

    #[test]
    fn each_character_has_its_own_quests() {
        let l = log(&(line("10:00:00", "Session mode: Regular") + &message("10:00:01", 10, "q1") + &line("11:00:00", "Session mode: PvpSeason") + &message("11:00:01", 10, "q2")));
        assert_eq!((l.quests["Regular"].len(), l.quests["PvpSeason"][0].0.as_str()), (1, "q2"));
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
        println!("mode {} raid {:?} last {:?}", log.mode, log.raid, log.last);
        let dir = std::env::temp_dir().join("rd-tarkov-book");
        for (mode, changes) in &log.quests {
            println!("{mode}: {}", serde_json::to_string(&needs(&book(&dir, mode).expect("quest data"), changes)).unwrap());
        }
    }
}
