//! What the player has marked in raids, for the goals that ask for a marker. The game's output log
//! names the place as a marker is about to go down, and shows it again once it is down. It says
//! nothing of the kind for any other goal: not for kills, places visited, or things picked up,
//! handed over or left somewhere.
use crate::tarkov::{seconds, stamp};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A marker put down.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Placed {
    pub at: String,
    /// The places it counts for, by the quest data's ids.
    pub zones: Vec<String>,
}

/// How long after the log names a place a marker there can still go down, in seconds.
const HOLD_S: i64 = 60;

/// Finds the markers put down in the lines of an output log.
#[derive(Default)]
struct Finder {
    /// The time of the last line that had one. What was called, and from where, is under it.
    at: String,
    /// Each place the player is putting something, when that began, and how often it was named.
    /// It can be named twice and taken back once with the marker down.
    open: Vec<(String, String, u32)>,
}

impl Finder {
    fn take(&mut self, line: &str) -> Option<Placed> {
        if let Some(at) = stamp(line) {
            self.at = at.replace(' ', "T");
        }
        let down = line.contains("g__BeaconPlaced|");
        let named = line.split_once("BPLACER.</b> Entered ").and_then(|(_, r)| r.split_once(": "));
        if !down && named.is_none() {
            return None;
        }
        self.open.retain(|(_, since, _)| seconds(since, &self.at) <= HOLD_S);
        if down {
            let zones: Vec<String> = self.open.drain(..).map(|(zone, ..)| zone).collect();
            return (!zones.is_empty()).then(|| Placed { at: self.at.clone(), zones });
        }
        let (what, zone) = named?;
        let zone = zone.trim();
        match (what, self.open.iter().position(|(z, ..)| z == zone)) {
            ("add", Some(i)) => self.open[i].2 += 1,
            ("add", None) => self.open.push((zone.into(), self.at.clone(), 1)),
            (_, Some(i)) if self.open[i].2 > 1 => self.open[i].2 -= 1,
            (_, Some(i)) => drop(self.open.remove(i)),
            _ => {}
        }
        None
    }
}

/// One run's output logs, read as far as they go. They grow to many megabytes, so only what is new
/// is read each time.
#[derive(Default)]
struct Run {
    folder: PathBuf,
    read: HashMap<PathBuf, u64>,
    finder: Finder,
    found: Vec<Placed>,
}

impl Run {
    fn new(folder: &Path) -> Run {
        Run { folder: folder.into(), ..Run::default() }
    }

    fn follow(&mut self) {
        use std::io::{Read, Seek, SeekFrom};
        let mut files: Vec<PathBuf> = std::fs::read_dir(&self.folder).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.to_string_lossy().contains(" output_")).collect();
        files.sort();
        for file in files {
            let read = self.read.entry(file.clone()).or_default();
            let mut new = Vec::new();
            let Ok(mut f) = std::fs::File::open(&file) else { continue };
            if f.seek(SeekFrom::Start(*read)).is_err() || f.read_to_end(&mut new).is_err() {
                continue;
            }
            // A line still being written is left for the next read.
            new.truncate(new.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1));
            *read += new.len() as u64;
            self.found.extend(String::from_utf8_lossy(&new).lines().filter_map(|l| self.finder.take(l)));
        }
    }
}

/// Every marker put down in the runs that left logs. What a finished run had is kept on disk, as
/// all of them together are close to a gigabyte.
#[derive(Default)]
pub struct Markers {
    kept: PathBuf,
    past: HashMap<String, Vec<Placed>>,
    now: Run,
}

impl Markers {
    pub fn load(kept: PathBuf) -> Markers {
        let past = std::fs::read_to_string(&kept).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Markers { kept, past, now: Run::default() }
    }

    /// Reads what is new in the newest of the runs, and those of the others not read before, newest
    /// first, until it has taken `most`. The next call goes on from there.
    pub fn follow(&mut self, runs: &[PathBuf], most: Duration) {
        let Some((newest, finished)) = runs.split_last() else { return };
        if self.now.folder != *newest {
            self.now = Run::new(newest);
        }
        self.now.follow();
        let before = self.past.len();
        let names: HashSet<String> = finished.iter().map(|r| name(r)).collect();
        self.past.retain(|run, _| names.contains(run));
        let mut changed = self.past.len() != before;
        let start = Instant::now();
        for folder in finished.iter().rev() {
            if self.past.contains_key(&name(folder)) {
                continue;
            }
            let mut run = Run::new(folder);
            run.follow();
            self.past.insert(name(folder), run.found);
            changed = true;
            if start.elapsed() >= most {
                break;
            }
        }
        if changed {
            self.keep();
        }
    }

    fn keep(&self) {
        if let Some(dir) = self.kept.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Err(e) = serde_json::to_string(&self.past).map_err(|e| e.to_string()).and_then(|t| std::fs::write(&self.kept, t).map_err(|e| e.to_string())) {
            eprintln!("tarkov: {}: {e}", self.kept.display());
        }
    }

    /// All of them, oldest first.
    pub fn all(&self) -> Vec<Placed> {
        let mut all: Vec<Placed> = self.past.values().flatten().chain(&self.now.found).cloned().collect();
        all.sort_by(|a, b| a.at.cmp(&b.at));
        all
    }
}

fn name(run: &Path) -> String {
    run.file_name().unwrap_or_default().to_string_lossy().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(time: &str, what: &str, zone: &str) -> String {
        format!("2026-12-28 {time}.100|1.4.0.1.49629|Info|output|<b>BPLACER.</b> Entered {what}: {zone}\r\n")
    }
    /// As the game writes it: what was called is under the line with the time.
    fn down(time: &str) -> String {
        format!("2026-12-28 {time}.500|1.4.0.1.49629|Info|output|SetConfirmCallback id:7\r\nUnityEngine.Debug:Log(Object)\r\nEFT.GetActionsClass:<GetAvailableActions>g__BeaconPlaced|23_1(Boolean)\r\n")
    }
    fn found(text: &str) -> Vec<(String, Vec<String>)> {
        let mut f = Finder::default();
        text.lines().filter_map(|l| f.take(l)).map(|p| (p.at, p.zones)).collect()
    }
    fn one(time: &str, zones: &[&str]) -> (String, Vec<String>) {
        (format!("2026-12-28T{time}.500"), zones.iter().map(|z| z.to_string()).collect())
    }

    #[test]
    fn a_marker_put_down_counts_for_the_place_named_before_it() {
        assert_eq!(found(&(named("19:00:00", "add", "fuel_ zone_2") + &down("19:00:03"))), [one("19:00:03", &["fuel_ zone_2"])]);
    }

    #[test]
    fn one_marker_can_count_for_two_places() {
        assert_eq!(found(&(named("19:00:00", "add", "a") + &named("19:00:00", "add", "b") + &down("19:00:03"))), [one("19:00:03", &["a", "b"])]);
    }

    #[test]
    fn a_place_taken_back_was_not_marked() {
        assert!(found(&(named("19:00:00", "add", "a") + &named("19:00:01", "removed", "a") + &down("19:00:03"))).is_empty());
    }

    #[test]
    fn a_place_named_twice_and_taken_back_once_still_counts() {
        let twice = named("19:00:00", "add", "a") + &named("19:00:00", "add", "a") + &named("19:00:01", "removed", "a");
        assert_eq!(found(&(twice + &down("19:00:03"))), [one("19:00:03", &["a"])]);
    }

    #[test]
    fn a_place_named_long_before_is_not_what_was_marked() {
        assert!(found(&(named("19:00:00", "add", "a") + &down("19:09:00"))).is_empty());
        assert_eq!(found(&(named("19:00:00", "add", "a") + &named("19:09:00", "add", "b") + &down("19:09:03"))), [one("19:09:03", &["b"])]);
    }

    #[test]
    fn each_marker_counts_once() {
        assert_eq!(found(&(named("19:00:00", "add", "a") + &down("19:00:03") + &named("19:00:04", "removed", "a") + &down("19:00:09"))).len(), 1);
        let again = named("19:00:00", "add", "a") + &down("19:00:03") + &named("19:00:04", "removed", "a") + &named("19:00:20", "add", "a") + &down("19:00:23");
        assert_eq!(found(&again).len(), 2, "taken back after it was down, which doesn't spoil the next");
    }

    struct Logs(PathBuf);
    impl Logs {
        fn new(name: &str) -> Logs {
            let dir = std::env::temp_dir().join(format!("rd-placed-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Logs(dir)
        }
        fn put(&self, run: &str, n: u32, text: &str) -> PathBuf {
            let folder = self.0.join(run);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join(format!("{run} output_00{n}.log")), text).unwrap();
            folder
        }
    }
    impl Drop for Logs {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn zones(m: &Markers) -> Vec<String> {
        m.all().into_iter().flat_map(|p| p.zones).collect()
    }
    const LONG: Duration = Duration::from_secs(60);

    #[test]
    fn the_run_that_is_on_is_read_as_it_grows() {
        let logs = Logs::new("grows");
        let mut m = Markers::load(logs.0.join("markers.json"));
        let (start, end) = (named("19:00:00", "add", "a"), down("19:00:03"));
        let (half, rest) = end.split_at(end.len() - 20);
        let run = logs.put("log_1", 0, &(start.clone() + half));
        m.follow(std::slice::from_ref(&run), LONG);
        assert!(zones(&m).is_empty(), "the line is still being written");
        logs.put("log_1", 0, &(start + half + rest));
        m.follow(std::slice::from_ref(&run), LONG);
        m.follow(std::slice::from_ref(&run), LONG);
        assert_eq!(zones(&m), ["a"]);
        logs.put("log_1", 1, &(named("20:00:00", "add", "b") + &down("20:00:03")));
        m.follow(&[run], LONG);
        assert_eq!(zones(&m), ["a", "b"], "a long run starts a second file");
    }

    #[test]
    fn a_finished_run_is_read_once_and_kept() {
        let logs = Logs::new("kept");
        let kept = logs.0.join("app").join("markers.json");
        let first = logs.put("log_1", 0, &(named("19:00:00", "add", "a") + &down("19:00:03")));
        let runs = [first, logs.put("log_2", 0, &(named("20:00:00", "add", "b") + &down("20:00:03")))];
        let mut m = Markers::load(kept.clone());
        m.follow(&runs, LONG);
        assert_eq!(zones(&m), ["a", "b"]);
        logs.put("log_1", 0, "");
        let mut m = Markers::load(kept.clone());
        m.follow(&runs, LONG);
        assert_eq!(zones(&m), ["a", "b"], "from the kept copy");
        assert!(!std::fs::read_to_string(&kept).unwrap().contains("log_2"), "it may not be finished");
        m.follow(&runs[1..], LONG);
        assert_eq!(zones(&m), ["b"], "its logs are gone, and with them the quests it was for");
    }

    #[test]
    fn a_long_past_is_read_a_little_at_a_time() {
        let logs = Logs::new("slowly");
        let runs = ["a", "b", "c"].map(|z| logs.put(&format!("log_{z}"), 0, &(named("19:00:00", "add", z) + &down("19:00:03"))));
        let mut m = Markers::load(logs.0.join("markers.json"));
        m.follow(&runs, Duration::ZERO);
        assert_eq!(zones(&m), ["b", "c"], "always one of them, the newest first");
        m.follow(&runs, Duration::ZERO);
        assert_eq!(zones(&m).len(), 3);
    }
}
