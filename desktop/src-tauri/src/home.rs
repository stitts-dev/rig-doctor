//! What is at this PC, for the wallpaper's home scene: the Claude sessions running here and the
//! devices on its network. Only names leave this file. No address of any kind is returned, logged
//! or sent anywhere, and the network is never scanned: the list is what the system already knows.

use serde::Serialize;
use serde_json::Value;
use std::net::Ipv4Addr;
use std::path::Path;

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
    pub name: String,
    #[serde(rename = "self")]
    pub is_self: bool,
    pub router: bool,
    /// Whether `name` is a real name, not "Device .NN".
    pub named: bool,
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
pub async fn home_agents(said: bool) -> Vec<Agent> {
    tauri::async_runtime::spawn_blocking(move || agents(said)).await.unwrap_or_default()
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

/// This PC, then what the neighbour table holds, by name only.
pub fn devices_from(me: &str, gateway: Option<Ipv4Addr>, rows: &[Neighbour], name_of: &dyn Fn(Ipv4Addr) -> Option<String>) -> Vec<Device> {
    let mut out = vec![Device { name: me.to_string(), is_self: true, router: false, named: true }];
    for r in rows {
        // Left out: entries not seen lately, and group and broadcast addresses, which are not devices.
        if !r.reachable || r.mac[0] & 1 == 1 || r.mac == [0; 6] {
            continue;
        }
        let router = Some(r.ip) == gateway;
        let known = if router { None } else { name_of(r.ip) }.map(|n| n.split('.').next().unwrap_or("").to_string()).filter(|n| !n.is_empty());
        out.push(Device {
            named: router || known.is_some(),
            name: if router { "Router".into() } else { known.unwrap_or_else(|| format!("Device .{}", r.ip.octets()[3])) },
            is_self: false,
            router,
        });
    }
    out
}

/// The devices this PC has lately seen on its network.
#[tauri::command]
pub async fn home_devices() -> Vec<Device> {
    tauri::async_runtime::spawn_blocking(devices).await.unwrap_or_default()
}

#[cfg(not(windows))]
fn devices() -> Vec<Device> {
    Vec::new()
}

#[cfg(windows)]
fn devices() -> Vec<Device> {
    let me = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".into());
    // No way out (offline): this PC alone.
    let Some((gateway, rows)) = win::neighbours() else { return devices_from(&me, None, &[], &|_| None) };
    let keys: Vec<names::Key> = rows.iter().filter(|r| r.reachable && Some(r.ip) != gateway).map(|r| (r.ip, r.mac)).collect();
    names::look_up(&keys);
    devices_from(&me, gateway, &rows, &|ip| keys.iter().find(|k| k.0 == ip).and_then(names::of))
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

    #[test]
    fn this_pc_is_first_and_self() {
        let d = devices_from("SAMPLE-PC", None, &[], &|_| None);
        assert_eq!(d.len(), 1);
        assert!(d[0].is_self && d[0].name == "SAMPLE-PC");
    }

    #[test]
    fn gateway_is_router() {
        let d = devices_from("PC", Some(Ipv4Addr::new(192, 0, 2, 1)), &[n(1, 2, true)], &|_| None);
        assert!(d[1].router && d[1].named && d[1].name == "Router");
    }

    #[test]
    fn unnamed_uses_last_octet_only() {
        let d = devices_from("PC", None, &[n(42, 2, true)], &|_| None);
        assert_eq!(d[1].name, "Device .42");
        assert!(!d[1].named);
    }

    #[test]
    fn name_drops_domain() {
        let d = devices_from("PC", None, &[n(7, 2, true)], &|_| Some("sample-tv.lan".into()));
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
        assert_eq!(devices_from("PC", None, &rows, &|_| None).len(), 1);
    }

    #[test]
    fn no_address_in_output() {
        let d = devices_from("PC", None, &[n(42, 2, true)], &|_| None);
        let json = serde_json::to_string(&d).unwrap();
        assert!(!json.contains("192.0.2"));
        assert!(json.contains("\"self\":true"));
    }
}
