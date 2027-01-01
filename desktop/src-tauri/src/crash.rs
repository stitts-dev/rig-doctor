//! What happened when a game crashed or froze, for the mini screen and the deck. Windows writes both
//! down in its event logs, along with who held the memory when it ran out. Those logs are all that is
//! read here: never the game, and never a crash dump.

use crate::panel::{game_name, is_game, Panel};
use serde::Serialize;
use std::sync::Arc;
use std::time::{Duration, Instant};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
/// How long after a game closes its crash may still be written down: a dump of it is saved first.
const WAIT: Duration = Duration::from_secs(45);
/// Windows says memory ran out up to this long before the game gives in, or shortly after.
const BEFORE_MS: i64 = 180_000;
const AFTER_MS: i64 = 60_000;
/// On start, a crash this recent is still worth keeping at hand: running out of memory can close
/// this app too.
const RECENT_MS: i64 = 30 * 60_000;

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Cause {
    /// Windows had no memory left to give out.
    Memory,
    /// The graphics driver stopped and was started again.
    Driver,
    /// The game stopped answering and was closed.
    Froze,
    Crashed,
}

/// Memory at the moment it ran out: all that programs had asked for, against RAM and page file together.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Memory {
    pub used_gb: f64,
    pub limit_gb: f64,
    /// The programs that held the most, and how much.
    pub top: Vec<(String, f64)>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Crash {
    pub game: String,
    /// When, in UTC.
    pub at: String,
    pub cause: Cause,
    /// The file the crash was in.
    pub module: Option<String>,
    /// Times this game crashed or froze in the last day, this one included.
    pub times: usize,
    pub memory: Option<Memory>,
    /// The last GPU temperature before it.
    pub gpu_c: Option<u32>,
    /// Up on the mini screen by itself, until a key asks for a page.
    pub pinned: bool,
    /// Looked at with the deck's Hardware key.
    pub seen: bool,
}

fn between<'a>(text: &'a str, from: &str, to: &str) -> Option<&'a str> {
    let rest = &text[text.find(from)? + from.len()..];
    Some(&rest[..rest.find(to)?])
}

fn data<'a>(event: &'a str, name: &str) -> Option<&'a str> {
    between(event, &format!("<Data Name='{name}'>"), "<").filter(|v| !v.is_empty())
}

fn time(event: &str) -> Option<&str> {
    between(event, "SystemTime='", "'")
}

/// "2026-12-26T23:49:07.5707971Z" as milliseconds since 1970.
pub(crate) fn ms(stamp: &str) -> Option<i64> {
    let n = |r: std::ops::Range<usize>| stamp.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    // Days since 1970, counting years from March so a leap day comes last.
    let y = if m <= 2 { y - 1 } else { y };
    let days = 365 * y + y / 4 - y / 100 + y / 400 + (153 * ((m + 9) % 12) + 2) / 5 + d - 1 - 719_468;
    Some((((days * 24 + n(11..13)?) * 60 + n(14..16)?) * 60 + n(17..19)?) * 1000 + n(20..23).unwrap_or(0))
}

fn memory_of(event: &str) -> Option<Memory> {
    let gb = |text: &str, tag: &str| Some((between(text, &format!("<{tag}>"), "<")?.parse::<f64>().ok()? / GIB * 10.0).round() / 10.0);
    let top = event.split("<Process_").skip(1).filter_map(|p| Some((between(p, "<Name>", "<").filter(|n| !n.is_empty())?.trim_end_matches(".exe").to_string(), gb(p, "CommitCharge")?)));
    Some(Memory { used_gb: gb(event, "SystemCommitCharge")?, limit_gb: gb(event, "SystemCommitLimit")?, top: top.take(3).collect() })
}

/// The newest crash of the game with this process id, or of any game when None. Both logs are
/// newest first.
fn find(apps: &str, system: &str, pid: Option<u32>) -> Option<Crash> {
    let id = |e: &str| u32::from_str_radix(data(e, "ProcessId")?.trim_start_matches("0x"), 16).ok();
    let all: Vec<&str> = apps.split("<Event ").skip(1).collect();
    let event = all.iter().find(|e| match pid {
        Some(pid) => id(e) == Some(pid),
        None => data(e, "AppName").is_some_and(|exe| is_game(exe, data(e, "AppPath").or(data(e, "ExeFileName")), false, None)),
    })?;
    let exe = data(event, "AppName")?;
    let at = time(event)?;
    let when = ms(at)?;
    // A game that froze and then crashed is in the log twice.
    let mut runs: Vec<_> = all.iter().filter(|e| data(e, "AppName") == Some(exe)).map(|e| id(e)).collect();
    runs.sort();
    runs.dedup();
    let near = |provider: &str| {
        system.split("<Event ").skip(1).find(|e| e.contains(&format!("Provider Name='{provider}'")) && time(e).and_then(ms).is_some_and(|t| (when - BEFORE_MS..=when + AFTER_MS).contains(&t)))
    };
    let memory = near("Microsoft-Windows-Resource-Exhaustion-Detector").and_then(memory_of);
    let cause = if memory.is_some() {
        Cause::Memory
    } else if near("Display").is_some() {
        Cause::Driver
    } else if event.contains("Provider Name='Application Hang'") {
        Cause::Froze
    } else {
        Cause::Crashed
    };
    Some(Crash { game: game_name(exe, ""), at: at.into(), cause, module: data(event, "ModuleName").map(Into::into), times: runs.len(), memory, gpu_c: None, pinned: true, seen: false })
}

const CRASHES: &str = "Provider[@Name='Application Error' or @Name='Application Hang']";
const TROUBLE: &str = "(Provider[@Name='Microsoft-Windows-Resource-Exhaustion-Detector'] and EventID=2004) or (Provider[@Name='Display'] and EventID=4101)";

fn log(name: &str, which: &str, days: u64) -> String {
    let query = format!("/q:*[System[({which}) and TimeCreated[timediff(@SystemTime) <= {}]]]", days * 86_400_000);
    crate::run_capture("wevtutil", &["qe", name, &query, "/f:xml", "/rd:true", "/c:200"]).unwrap_or_default()
}

/// Each game crash of the last month, and what it came from.
pub fn lately() -> Vec<(String, &'static str)> {
    crashes(&log("Application", CRASHES, 30), &log("System", TROUBLE, 30))
}

fn crashes(apps: &str, system: &str) -> Vec<(String, &'static str)> {
    let mut seen = Vec::new();
    apps.split("<Event ")
        .skip(1)
        .filter_map(|e| {
            // One event at a time, so a process id that Windows used again is not taken for the same run.
            let one = format!("<Event {e}");
            let run = (data(e, "AppName")?.to_string(), data(e, "ProcessId")?.to_string());
            let c = find(&one, system, None)?;
            if seen.contains(&run) {
                return None;
            }
            seen.push(run);
            Some((c.game, match c.cause { Cause::Memory => "out of memory", Cause::Driver => "graphics driver", Cause::Froze => "froze", Cause::Crashed => "crashed" }))
        })
        .collect()
}

fn read(pid: Option<u32>) -> Option<Crash> {
    let apps = log("Application", CRASHES, 1);
    // Most games that close have not crashed.
    find(&apps, "", pid)?;
    find(&apps, &log("System", TROUBLE, 1), pid)
}

/// Waits for the game being played to close, then looks up whether it crashed.
#[cfg(windows)]
pub fn follow(panel: Arc<Panel>) {
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    if let Some(old) = read(None).filter(|c| ms(&c.at).is_some_and(|t| now() - t < RECENT_MS)) {
        *panel.crash.lock().unwrap() = Some(Crash { pinned: false, seen: true, ..old });
    }
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let Some(pid) = *panel.playing.lock().unwrap() else { continue };
        if crate::panel::running(pid) {
            continue;
        }
        let gpu_c = crate::panel::read(&panel).ok().and_then(|s| s.gpu).map(|g| g.temp_c);
        let closed = Instant::now();
        while closed.elapsed() < WAIT {
            if read(Some(pid)).is_some() {
                // Windows' note about memory can come a few seconds after the crash itself.
                std::thread::sleep(Duration::from_secs(5));
                *panel.crash.lock().unwrap() = read(Some(pid)).map(|c| Crash { gpu_c, ..c });
                break;
            }
            std::thread::sleep(Duration::from_secs(3));
        }
        let mut playing = panel.playing.lock().unwrap();
        if *playing == Some(pid) {
            *playing = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(provider: &str, at: &str, exe: &str, pid: &str, more: &str) -> String {
        format!("<Event xmlns='x'><System><Provider Name='{provider}' Guid='{{a}}'/><TimeCreated SystemTime='{at}'/></System><EventData><Data Name='AppName'>{exe}</Data><Data Name='ProcessId'>{pid}</Data>{more}</EventData></Event>")
    }

    fn logs() -> (String, String) {
        let tarkov = r"<Data Name='ModuleName'>UnityPlayer.dll</Data><Data Name='AppPath'>D:\Battlestate Games\Escape from Tarkov\EscapeFromTarkov.exe</Data>";
        let hang = r"<Data Name='ExeFileName'>D:\Battlestate Games\Escape from Tarkov\EscapeFromTarkov.exe</Data>";
        let apps = app("Application Error", "2026-12-26T23:49:13.0081090Z", "dwm.exe", "0x4300", "")
            + &app("Application Error", "2026-12-26T23:49:07.5707971Z", "EscapeFromTarkov.exe", "0xb5d4", tarkov)
            + &app("Application Hang", "2026-12-26T23:46:49.3039433Z", "EscapeFromTarkov.exe", "0x7c98", hang)
            + &app("Application Error", "2026-12-26T12:00:00.0000000Z", "EscapeFromTarkov.exe", "0x10", tarkov);
        let system = "<Event xmlns='x'><System><Provider Name='Microsoft-Windows-Resource-Exhaustion-Detector' Guid='{b}'/><TimeCreated SystemTime='2026-12-26T23:49:07.6345152Z'/></System><SystemCommitLimit>84985249792</SystemCommitLimit><SystemCommitCharge>84720308224</SystemCommitCharge><ProcessInfo><Process_1><Name>EscapeFromTarkov.exe</Name><CommitCharge>41315270656</CommitCharge></Process_1><Process_2><Name>LeagueClient.exe</Name><CommitCharge>1418530816</CommitCharge></Process_2><Process_3><Name></Name><CommitCharge>0</CommitCharge></Process_3></ProcessInfo></Event>";
        (apps, system.into())
    }

    #[test]
    fn out_of_memory_says_who_held_it() {
        let (apps, system) = logs();
        let c = find(&apps, &system, None).unwrap();
        assert_eq!((c.cause, c.times, c.module.as_deref()), (Cause::Memory, 3, Some("UnityPlayer.dll")), "a crash of Windows' own is passed over");
        let m = c.memory.unwrap();
        assert_eq!((m.used_gb, m.limit_gb), (78.9, 79.1));
        assert_eq!(m.top, [("EscapeFromTarkov".to_string(), 38.5), ("LeagueClient".to_string(), 1.3)]);
    }

    #[test]
    fn a_crash_is_matched_by_process_and_cause_by_time() {
        let (apps, system) = logs();
        assert_eq!(find(&apps, "", Some(0x7c98)).unwrap().cause, Cause::Froze);
        assert_eq!(find(&apps, &system, Some(0x10)).unwrap().cause, Cause::Crashed, "memory ran out hours later");
        assert_eq!(find(&apps, &system, Some(1)), None, "closed the ordinary way");
        let reset = "<Event xmlns='x'><Provider Name='Display'/><TimeCreated SystemTime='2026-12-26T11:59:58.0000000Z'/></Event>";
        assert_eq!(find(&apps, reset, Some(0x10)).unwrap().cause, Cause::Driver);
    }

    #[test]
    fn a_months_crashes_one_by_one() {
        let (apps, system) = logs();
        let tarkov = |cause| ("Escape from Tarkov".to_string(), cause);
        assert_eq!(crashes(&apps, &system), [tarkov("out of memory"), tarkov("froze"), tarkov("crashed")]);
    }

    #[test]
    fn stamps_to_milliseconds() {
        assert_eq!(ms("1970-01-01T00:00:00.0000000Z"), Some(0));
        assert_eq!(ms("2024-02-29T12:00:00.5000000Z"), Some(1_709_208_000_500));
        assert_eq!(ms("2026-12-26T23:49:07.5707971Z"), Some(1_798_328_947_570));
        assert_eq!(ms("nonsense"), None);
    }

    /// `cargo test real_crash -- --ignored --nocapture`: the newest game crash on this PC.
    #[test]
    #[ignore]
    fn real_crash() {
        println!("{:#?}", read(None));
    }
}
