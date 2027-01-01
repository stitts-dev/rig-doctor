//! What to take into a Tarkov raid, and what the Gunsmith quests want built.
//!
//! The kits are the player's own list: `kits.json` in the app's Tarkov folder. The app comes with
//! none, since what is worth taking changes with the season and the player. The one to take is the one whose gun the most active quests ask
//! for on the map, then the one meant for that map, then the first.
//!
//! The builds are the public quest data's: the numbers a gun has to reach and the parts it must
//! have. The data has no finished build, so neither does this. The quest's wiki page shows one.

use crate::tarkov::{step, Book, WIKI};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Piece {
    pub id: String,
    pub name: String,
    #[serde(default = "one")]
    pub count: u64,
}

fn one() -> u64 {
    1
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Gun {
    pub id: String,
    pub name: String,
    /// The gun put together, which has a picture of its own. Without it the bare gun's is shown.
    #[serde(default)]
    pub picture: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Kit {
    pub name: String,
    pub role: String,
    pub how: String,
    /// In roubles, when the list was written.
    #[serde(default)]
    pub cost: Option<u64>,
    /// The maps it is meant for.
    #[serde(default)]
    pub maps: Vec<String>,
    pub gun: Gun,
    pub ammo: Piece,
    pub gear: Vec<Piece>,
    /// The active quests its gun counts for on the map.
    #[serde(default, skip_deserializing)]
    pub quests: Vec<String>,
}

/// The kits, and the one to take.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Kits {
    /// The raid's map, or between raids that of the raid to play next.
    pub map: Option<String>,
    pub pick: usize,
    pub all: Vec<Kit>,
}

const KITS: &str = "kits.json";

fn parse_kits(text: &str) -> Result<Vec<Kit>, String> {
    let all: Vec<Kit> = serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| format!("That isn't a list of kits: {e}"))?;
    if all.is_empty() { Err("That list has no kits in it.".into()) } else { Ok(all) }
}

/// The player's own list. None when there is no list or it can't be read.
pub fn kits(dir: &Path) -> Vec<Kit> {
    let file = dir.join(KITS);
    if let Ok(text) = std::fs::read_to_string(&file) {
        match parse_kits(&text) {
            Ok(own) => return own,
            Err(e) => eprintln!("tarkov: {}: {e}", file.display()),
        }
    }
    Vec::new()
}

fn list<'a>(v: &'a Value) -> impl Iterator<Item = &'a Value> {
    v.as_array().into_iter().flatten()
}

fn has(v: &Value, id: &str) -> bool {
    list(v).any(|i| i == id)
}

/// Picks the kit for a map. `active` are the quests that are on.
pub(crate) fn choose(mut all: Vec<Kit>, book: &Book, active: &[&Value], map: Option<&str>) -> Kits {
    for kit in &mut all {
        kit.quests.clear();
        for task in active {
            let counts = list(&task["objectives"]).any(|o| {
                let here = list(&o["maps"]).next().is_none() || map.is_some_and(|m| list(&o["maps"]).filter_map(Value::as_str).any(|id| crate::tarkov::map_named(id) == Some(m)));
                // One that also asks for a part or for clothes isn't done with the kit as it is.
                let plain = ["usingWeaponMods", "wearing"].iter().all(|k| list(&o[*k]).next().is_none());
                o["type"] == "shoot" && o["optional"] != true && here && plain && has(&o["usingWeapon"], &kit.gun.id)
            });
            if counts {
                kit.quests.push(book.say(&task["name"]));
            }
        }
    }
    let worth = |k: &Kit| (k.quests.len(), map.is_some_and(|m| k.maps.iter().any(|on| on == m)));
    // The first of equals.
    let pick = (0..all.len()).rev().max_by_key(|i| worth(&all[*i])).unwrap_or(0);
    Kits { map: map.map(Into::into), pick, all }
}

// ---------- the Gunsmith ----------

/// One gun a quest wants built.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Build {
    pub quest: String,
    pub gun: String,
    /// The item whose picture shows it.
    pub picture: String,
    pub wiki: String,
    /// Whether the quest is on. The others are still to come.
    pub active: bool,
    pub level: u64,
    /// What it must reach, in words: ("Recoil", "≤ 850").
    pub specs: Vec<(String, String)>,
    pub parts: Vec<Piece>,
    /// Kinds of part, where any one will do.
    pub any: Vec<String>,
}

impl Build {
    /// Tells it from every other. One quest can want several guns.
    pub fn key(&self) -> String {
        format!("{}/{}", self.quest, self.gun)
    }
}

/// The guns to build, and the one being looked at. None is the first.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Bench {
    pub all: Vec<Build>,
    pub at: usize,
}

/// The guns to build as last worked out, and the player's kits. The guns are kept on disk, so they
/// are there when the game isn't.
#[derive(Default)]
pub struct Store(Mutex<(Vec<Build>, Option<String>)>, Mutex<Vec<Kit>>);

const KEPT: &str = "gunsmith.json";

impl Store {
    pub fn open(dir: &Path) -> Store {
        let kept = std::fs::read_to_string(dir.join(KEPT)).ok().and_then(|t| serde_json::from_str(&t).ok());
        Store(Mutex::new((kept.unwrap_or_default(), None)), Mutex::new(kits(dir)))
    }

    pub fn kits(&self) -> Vec<Kit> {
        self.1.lock().map(|k| k.clone()).unwrap_or_default()
    }

    /// Reads the player's list again, in case they changed it.
    pub fn read_kits(&self, dir: &Path) {
        if let Ok(mut now) = self.1.lock() {
            *now = kits(dir);
        }
    }

    /// Takes a new list from the player, and keeps the one it replaces beside it.
    fn save_kits(&self, text: &str, dir: &Path) -> Result<(), String> {
        let new = parse_kits(text)?;
        let file = dir.join(KITS);
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        if file.exists() {
            std::fs::copy(&file, dir.join("kits.old.json")).map_err(|e| e.to_string())?;
        }
        std::fs::write(&file, text).map_err(|e| e.to_string())?;
        *self.1.lock().map_err(|e| e.to_string())? = new;
        Ok(())
    }

    pub fn put(&self, new: Vec<Build>, dir: &Path) {
        let Ok(mut now) = self.0.lock() else { return };
        if now.0 == new {
            return;
        }
        let file = dir.join(KEPT);
        if let Err(e) = serde_json::to_string(&new).map_err(|e| e.to_string()).and_then(|t| std::fs::write(&file, t).map_err(|e| e.to_string())) {
            eprintln!("tarkov: {}: {e}", file.display());
        }
        now.0 = new;
    }

    pub fn any(&self) -> bool {
        self.0.lock().is_ok_and(|b| !b.0.is_empty())
    }

    pub fn bench(&self) -> Bench {
        let Ok(now) = self.0.lock() else { return Bench::default() };
        let at = now.0.iter().position(|b| Some(b.key()) == now.1).unwrap_or(0);
        Bench { all: now.0.clone(), at }
    }

    pub fn step(&self, by: isize) {
        let Ok(mut now) = self.0.lock() else { return };
        let all: Vec<String> = now.0.iter().map(Build::key).collect();
        let from = now.1.clone().filter(|k| all.contains(k)).or_else(|| all.first().cloned());
        now.1 = step(&all, from.as_ref(), by);
    }

    /// The wiki page of the one being looked at.
    pub fn wiki(&self) -> Option<String> {
        let b = self.bench();
        b.all.get(b.at).map(|b| b.wiki.clone()).filter(|w| w.starts_with(WIKI))
    }
}

/// What the app's own window shows of all this.
#[derive(Serialize)]
pub struct Loadout {
    /// False where Tarkov isn't followed: every OS but Windows.
    supported: bool,
    /// Whether the game runs. Without it there is no map to pick a kit for.
    playing: bool,
    raid: bool,
    kits: Kits,
    bench: Bench,
    /// The page on the mini screen, or None when there is no such display.
    mini: Option<crate::panel::Page>,
}

#[tauri::command(async)]
pub fn loadout_read(app: AppHandle, store: State<'_, Arc<Store>>) -> Loadout {
    let now = app.try_state::<Arc<crate::tarkov::Watch>>().and_then(|w| w.now());
    let panel = app.try_state::<Arc<crate::panel::Panel>>();
    Loadout {
        supported: cfg!(windows),
        playing: now.is_some(),
        raid: now.as_ref().is_some_and(|t| t.raid.is_some()),
        // While the game starts, its quests haven't been read and it has no kits yet.
        kits: now.map(|t| t.kits).filter(|k| !k.all.is_empty()).unwrap_or_else(|| Kits { map: None, pick: 0, all: store.kits() }),
        bench: store.bench(),
        mini: panel.filter(|p| p.active.load(std::sync::atomic::Ordering::Relaxed)).and_then(|p| p.shown.lock().ok().map(|s| *s)),
    }
}

/// Takes the text of a kits file the player picked.
#[tauri::command(async)]
pub fn loadout_kits(app: AppHandle, store: State<'_, Arc<Store>>, text: String) -> Result<(), String> {
    store.save_kits(&text, &crate::app_dir(&app).join("tarkov"))
}

const KINDS: &[(&str, &str)] = &[("550aa4cd4bdc2dd8348b456c", "Any suppressor"), ("55818b164bdc2ddc698b456c", "Any tactical device"), ("55818af64bdc2d5b648b4570", "Any foregrip")];

fn specs(of: &Value) -> Vec<(String, String)> {
    let ask = |k: &str| {
        let n = of[k]["value"].as_f64().filter(|n| *n > 0.0)?;
        let sign = match of[k]["compareMethod"].as_str()? {
            ">=" => "\u{2265}",
            "<=" => "\u{2264}",
            other => other,
        };
        Some((sign.to_string(), n))
    };
    let mut out = Vec::new();
    for (key, name, unit) in [("ergonomics", "Ergonomics", ""), ("recoil", "Recoil", ""), ("magazineCapacity", "Magazine", ""), ("weight", "Weight", " kg"), ("effectiveDistance", "Range", " m"), ("accuracy", "Accuracy", ""), ("muzzleVelocity", "Velocity", " m/s"), ("durability", "Durability", "")] {
        if let Some((sign, n)) = ask(key) {
            out.push((name.into(), format!("{sign} {n}{unit}")));
        }
    }
    // Its room in the stash: across, then down.
    let size = match (ask("width"), ask("height")) {
        (Some((a, w)), Some((b, h))) if a == b => Some(format!("{a} {w}\u{d7}{h}")),
        (Some((a, w)), Some((b, h))) => Some(format!("{a} {w} \u{d7} {b} {h}")),
        (Some((a, w)), None) => Some(format!("{a} {w} wide")),
        (None, Some((b, h))) => Some(format!("{b} {h} high")),
        (None, None) => None,
    };
    out.extend(size.map(|s| ("Size".into(), s)));
    out
}

/// "MP-133" from "Modify an MP-133 to comply with the given specifications".
fn gun_in(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("Modify ")?.split_once(" to comply")?.0;
    Some(rest.strip_prefix("an ").or_else(|| rest.strip_prefix("a ")).unwrap_or(rest))
}

/// The guns to build: the active quests' first, then those of quests still to come. A quest that
/// waits for another is left out until that one is done.
pub(crate) fn builds(book: &Book, active: &[&Value], finished: &HashSet<&str>) -> Vec<Build> {
    let on: HashSet<&str> = active.iter().filter_map(|t| t["id"].as_str()).collect();
    let mut all: Vec<_> = Vec::new();
    for (id, task) in &book.tasks {
        let now = on.contains(id.as_str());
        let open = list(&task["taskRequirements"]).all(|r| {
            let quest = r["task"].as_str().unwrap_or_default();
            (has(&r["status"], "complete") && finished.contains(quest)) || (has(&r["status"], "active") && on.contains(quest))
        });
        if !now && (finished.contains(id.as_str()) || !open) {
            continue;
        }
        // The data has no order for them. What unlocks one, and how much of it, is the nearest to it.
        let gate = &task["otherRequirements"][0];
        for (i, o) in list(&task["objectives"]).enumerate().filter(|(_, o)| o["type"] == "buildWeapon" && o["optional"] != true) {
            let item = o["item"].as_str().unwrap_or_default();
            let text = book.say(&o["description"]);
            let build = Build {
                quest: book.say(&task["name"]),
                gun: gun_in(&text).unwrap_or(book.name(item)).into(),
                picture: book.whole(item).unwrap_or(item).into(),
                wiki: task["wikiLink"].as_str().unwrap_or_default().into(),
                active: now,
                level: task["minPlayerLevel"].as_u64().unwrap_or(0),
                specs: specs(&o["buildAttributes"]),
                parts: list(&o["containsAll"]).filter_map(Value::as_str).map(|id| Piece { id: id.into(), name: book.name(id).into(), count: 1 }).collect(),
                any: list(&o["containsCategory"]).filter_map(Value::as_str).map(|c| KINDS.iter().find(|(id, _)| *id == c).map_or("Another part, see the wiki", |(_, name)| name).into()).collect(),
            };
            let order = (!now, build.level, gate["variableId"].as_str().unwrap_or_default(), gate["value"].as_u64().unwrap_or(0), build.quest.clone(), i);
            all.push((order, build));
        }
    }
    all.sort_by(|(a, _), (b, _)| a.cmp(b));
    all.into_iter().map(|(_, b)| b).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const WOODS: &str = "5704e3c2d2720bac5b8b4567";
    const SKS: &str = "587e02ff24597743df3deaeb";
    const KEDR: &str = "57d14d2524597714373db789";

    fn book(tasks: Value) -> Book {
        let words = json!({ "data": { "d1": "Modify an MP-133 to comply with the given specifications" } });
        let items = json!({ "data": { "g1 Name": "MP-133 shotgun", "g2 Name": "MP-133 shotgun Default", "p1 Name": "Laser" } });
        Book::parse(&json!({ "data": { "tasks": tasks } }).to_string(), &words.to_string(), &items.to_string(), "{}").unwrap()
    }
    fn kill(id: &str, maps: &[&str], guns: &[&str]) -> Value {
        json!({ "id": id, "name": id, "objectives": [{ "type": "shoot", "maps": maps, "usingWeapon": guns, "usingWeaponMods": [], "wearing": [] }] })
    }
    fn some_kits() -> Vec<Kit> {
        let kit = |name: &str, maps: &[&str], gun: &str| json!({ "name": name, "role": "", "how": "", "maps": maps, "gun": { "id": gun, "name": gun }, "ammo": { "id": "a", "name": "A" }, "gear": [] });
        serde_json::from_value(json!([kit("Any", &[], KEDR), kit("Long", &["Woods", "Lighthouse"], SKS), kit("Close", &["Factory"], "g9")])).unwrap()
    }
    fn picked(active: &[&Value], map: Option<&str>) -> String {
        let k = choose(some_kits(), &book(json!({})), active, map);
        k.all[k.pick].name.clone()
    }

    #[test]
    fn the_kit_for_the_map() {
        assert_eq!(picked(&[], None), "Any");
        assert_eq!(picked(&[], Some("Customs")), "Any", "none is meant for it");
        assert_eq!(picked(&[], Some("Woods")), "Long");
        assert_eq!(picked(&[], Some("Factory")), "Close");
    }

    #[test]
    fn a_quest_that_wants_a_gun_goes_before_the_map() {
        let on_woods = kill("q1", &[WOODS], &[KEDR]);
        assert_eq!(picked(&[&on_woods], Some("Woods")), "Any");
        assert_eq!(picked(&[&on_woods], Some("Lighthouse")), "Long", "it counts on Woods only");
        let anywhere = kill("q2", &[], &[SKS]);
        assert_eq!(picked(&[&anywhere], Some("Factory")), "Long");
        let mut scoped = anywhere.clone();
        scoped["objectives"][0]["usingWeaponMods"] = json!([["x"]]);
        assert_eq!(picked(&[&scoped], Some("Factory")), "Close", "the kit lacks the part");
        assert_eq!(picked(&[&kill("q3", &[], &[])], Some("Factory")), "Close", "any gun will do");
    }

    #[test]
    fn the_players_own_kits() {
        let dir = std::env::temp_dir().join(format!("rd-kits-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(kits(&dir).is_empty());
        std::fs::write(dir.join("kits.json"), r#"[{"name":"Mine","role":"r","how":"h","gun":{"id":"g","name":"G"},"ammo":{"id":"a","name":"A"},"gear":[]}]"#).unwrap();
        assert_eq!(kits(&dir).iter().map(|k| k.name.as_str()).collect::<Vec<_>>(), ["Mine"]);
        std::fs::write(dir.join("kits.json"), "[{").unwrap();
        assert!(kits(&dir).is_empty(), "one that can't be read is left alone");
        let s = Store::open(&dir);
        assert!(s.save_kits("[]", &dir).is_err() && s.save_kits("{", &dir).is_err());
        assert_eq!(std::fs::read_to_string(dir.join("kits.json")).unwrap(), "[{", "a bad list replaces nothing");
        let new = serde_json::to_string(&some_kits()).unwrap();
        s.save_kits(&new, &dir).unwrap();
        assert_eq!((s.kits().len(), kits(&dir).len()), (3, 3));
        assert_eq!(std::fs::read_to_string(dir.join("kits.old.json")).unwrap(), "[{", "the old one is kept");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_build_in_words() {
        let at = |n: f64, how: &str| json!({ "compareMethod": how, "value": n });
        let goal = json!({ "type": "buildWeapon", "description": "d1", "item": "g1", "containsAll": ["p1"], "containsCategory": ["55818b164bdc2ddc698b456c", "new"],
            "buildAttributes": { "ergonomics": at(47.0, ">="), "recoil": at(850.0, "<="), "weight": at(3.8, "<="), "accuracy": at(0.0, ">="), "width": at(4.0, "<="), "height": at(1.0, "<=") } });
        let task = json!({ "id": "a", "name": "a", "minPlayerLevel": 2, "taskRequirements": [], "objectives": [goal] });
        let b = book(json!({ "a": task }));
        let all = builds(&b, &[&task], &HashSet::new());
        assert_eq!((all[0].gun.as_str(), all[0].picture.as_str(), all[0].active), ("MP-133", "g2", true));
        let words: Vec<_> = all[0].specs.iter().map(|(k, v)| format!("{k} {v}")).collect();
        assert_eq!(words, ["Ergonomics \u{2265} 47", "Recoil \u{2264} 850", "Weight \u{2264} 3.8 kg", "Size \u{2264} 4\u{d7}1"]);
        assert_eq!(all[0].parts[0].name, "Laser");
        assert_eq!(all[0].any, ["Any tactical device", "Another part, see the wiki"]);
    }

    #[test]
    fn active_builds_first_and_none_that_is_done_or_waits() {
        let task = |id: &str, level: u64, after: &[&str]| {
            let needs: Vec<Value> = after.iter().map(|t| json!({ "task": t, "status": ["complete"] })).collect();
            json!({ "id": id, "name": id, "minPlayerLevel": level, "taskRequirements": needs, "objectives": [{ "type": "buildWeapon", "item": "g1" }] })
        };
        let all = json!({ "done": task("done", 1, &[]), "low": task("low", 5, &["done"]), "high": task("high", 40, &[]), "on": task("on", 50, &["low"]), "waits": task("waits", 2, &["high"]) });
        let b = book(all.clone());
        let got = builds(&b, &[&all["on"]], &HashSet::from(["done"]));
        assert_eq!(got.iter().map(|b| (b.quest.as_str(), b.active)).collect::<Vec<_>>(), [("on", true), ("low", false), ("high", false)]);
    }

    #[test]
    fn the_bench_steps_and_is_kept() {
        let task = |id: &str| json!({ "id": id, "name": id, "taskRequirements": [], "wikiLink": format!("{WIKI}{id}"), "objectives": [{ "type": "buildWeapon", "item": "g1" }] });
        let dir = std::env::temp_dir().join(format!("rd-bench-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let s = Store::open(&dir);
        assert!(!s.any() && s.wiki().is_none());
        s.step(1);
        let both = builds(&book(json!({ "a": task("a"), "b": task("b") })), &[], &HashSet::new());
        s.put(both.clone(), &dir);
        assert_eq!((s.bench().at, s.wiki()), (0, Some(format!("{WIKI}a"))));
        s.step(1);
        assert_eq!((s.bench().at, s.wiki()), (1, Some(format!("{WIKI}b"))));
        s.put(both[1..].to_vec(), &dir);
        assert_eq!(s.bench().at, 0, "still the same gun");
        s.put(both[..1].to_vec(), &dir);
        assert_eq!(s.bench().at, 0, "the one picked is built");
        assert_eq!(Store::open(&dir).bench().all, both[..1]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Prints what the real quest data and kits give: `RD_BOOK=<folder of the app's Tarkov files>`.
    #[test]
    #[ignore]
    fn real_data() {
        let dir = std::path::PathBuf::from(std::env::var("RD_BOOK").unwrap());
        let [tasks, words, items] = ["tasks", "tasks_en", "items_en"].map(|n| std::fs::read_to_string(dir.join(format!("pvp-season-{n}.json"))).unwrap());
        let b = Book::parse(&tasks, &words, &items, "{}").unwrap();
        let all: Vec<&Value> = b.tasks.values().collect();
        println!("{}", serde_json::to_string(&Bench { all: builds(&b, &all, &HashSet::new()), at: 0 }).unwrap());
        println!("{}", serde_json::to_string(&Bench { all: builds(&b, &[], &HashSet::new()), at: 0 }).unwrap());
        for m in ["Woods", "Customs", "Factory", "Shoreline"] {
            println!("{m}: {}", serde_json::to_string(&choose(kits(&dir), &b, &[], Some(m))).unwrap());
        }
    }
}
