//! What the deck's Mic, Desktop and Clip keys do on this PC (src/deck.rs answers for them): mute
//! every microphone, swap between Windows' virtual desktops, one of them for coding, and save clips
//! with NVIDIA's Instant Replay.
//!
//! Windows has no public way to switch desktops, so this presses its own shortcut and reads which
//! desktop is up from the registry, where Explorer keeps it.

use serde::Deserialize;

/// The coding desktop's name, and the one given to the desktop that was there before it.
pub const CODE: &str = "Code";
#[cfg_attr(not(windows), allow(dead_code))]
const FIRST: &str = "Games";

/// A program the coding desktop starts with, from deck.json. One already running is left alone.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Program {
    pub run: String,
    #[serde(default)]
    pub args: Vec<String>,
}

/// Decides when a game opening or closing turns Instant Replay on or off. Only the change counts, so
/// stopping it by hand in the middle of a game stays stopped until the next one.
#[derive(Default)]
pub struct AutoClip {
    playing: bool,
    /// Looks in a row that disagreed with `playing`.
    changed: u8,
}

impl AutoClip {
    /// Takes one look at whether a game is running. Two in a row settle it, so a game that restarts
    /// itself is still the same game. Returns what to turn Instant Replay to, when it is time.
    pub fn look(&mut self, game: bool) -> Option<bool> {
        self.changed = if game == self.playing { 0 } else { self.changed + 1 };
        if self.changed < 2 {
            return None;
        }
        *self = AutoClip { playing: game, changed: 0 };
        Some(game)
    }
}

/// What the NVIDIA app's control program answered to the request numbered 2, or None for any other
/// line it writes.
#[cfg_attr(not(windows), allow(dead_code))]
fn nvidia_answer(line: &str) -> Option<Result<(), String>> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    if v["id"] != 2 {
        return None;
    }
    let r = &v["result"];
    if r.is_object() && r["isError"] != true {
        return Some(Ok(()));
    }
    Some(Err(v["error"]["message"].as_str().or(r["content"][0]["text"].as_str()).unwrap_or("The NVIDIA app refused.").into()))
}

type Id = [u8; 16];

/// The desktops in order, each with its name if it was given one, and which is up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Desktops {
    pub all: Vec<(Id, Option<String>)>,
    pub current: usize,
}

impl Desktops {
    pub fn name(&self) -> String {
        match self.all.get(self.current) {
            Some((_, Some(name))) => name.clone(),
            _ => format!("Desktop {}", self.current + 1),
        }
    }

    pub fn code(&self) -> Option<usize> {
        self.all.iter().position(|(_, n)| n.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(CODE)))
    }

    pub fn on_code(&self) -> bool {
        self.code() == Some(self.current)
    }
}

/// Reads Explorer's list: 16 bytes for each desktop, one after the other.
pub fn desktops_from(ids: &[u8], current: &[u8], name_of: impl Fn(&Id) -> Option<String>) -> Option<Desktops> {
    let ids: Vec<Id> = ids.chunks_exact(16).filter_map(|c| c.try_into().ok()).collect();
    let current = ids.iter().position(|id| id[..] == *current)?;
    Some(Desktops { all: ids.into_iter().map(|id| (id, name_of(&id).filter(|n| !n.trim().is_empty()))).collect(), current })
}

/// An id the way the registry spells it: "{ABC6F582-A7B2-4246-852A-B89CFD525496}".
pub fn spell(id: &Id) -> String {
    let hex = |b: &[u8]| b.iter().map(|b| format!("{b:02X}")).collect::<String>();
    let back = |b: &[u8]| hex(&b.iter().rev().copied().collect::<Vec<_>>());
    format!("{{{}-{}-{}-{}-{}}}", back(&id[..4]), back(&id[4..6]), back(&id[6..8]), hex(&id[8..10]), hex(&id[10..]))
}

/// Whether a program is already running, by its file name.
pub fn is_running(run: &str, names: &[String]) -> bool {
    let file = run.rsplit(['/', '\\']).next().unwrap_or(run);
    names.iter().any(|n| n.eq_ignore_ascii_case(file))
}

#[cfg(windows)]
pub use win::{clip, desktops, follow_games, mic_muted, replay_on, stop_replay, toggle_mic, toggle_work};

#[cfg(windows)]
mod win {
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eCapture, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED};
    use windows_sys::Win32::System::Registry::{RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_SZ};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VK_CONTROL, VK_LEFT, VK_LWIN, VK_RIGHT,
    };

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";
    const VK_D: u16 = 0x44;

    // ---------- desktops ----------

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn read(key: &str, value: &str, kind: u32) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; 4096];
        let mut len = buf.len() as u32;
        // SAFETY: both strings end in a zero, and `len` is the buffer's size in bytes.
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(value).as_ptr(), kind, std::ptr::null_mut(), buf.as_mut_ptr().cast(), &mut len) };
        (r == 0).then(|| {
            buf.truncate(len as usize);
            buf
        })
    }

    fn name_key(id: &Id) -> String {
        format!(r"{KEY}\Desktops\{}", spell(id))
    }

    fn name_of(id: &Id) -> Option<String> {
        let raw = read(&name_key(id), "Name", RRF_RT_REG_SZ)?;
        let units: Vec<u16> = raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|u| *u != 0).collect();
        Some(String::from_utf16_lossy(&units))
    }

    fn set_name(id: &Id, name: &str) {
        let data = wide(name);
        // SAFETY: as in `read`; the length covers the closing zero.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, wide(&name_key(id)).as_ptr(), wide("Name").as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32) };
    }

    pub fn desktops() -> Option<Desktops> {
        desktops_from(&read(KEY, "VirtualDesktopIDs", RRF_RT_REG_BINARY)?, &read(KEY, "CurrentVirtualDesktop", RRF_RT_REG_BINARY)?, name_of)
    }

    /// Presses keys together, the last one last, and lets them go.
    fn press(keys: &[u16]) {
        let stroke = |vk: u16, up: bool| {
            let extended = if matches!(vk, VK_LWIN | VK_LEFT | VK_RIGHT) { KEYEVENTF_EXTENDEDKEY } else { 0 };
            let flags = extended | if up { KEYEVENTF_KEYUP } else { 0 };
            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
        };
        let all: Vec<INPUT> = keys.iter().map(|k| stroke(*k, false)).chain(keys.iter().rev().map(|k| stroke(*k, true))).collect();
        // SAFETY: the count and size describe `all`.
        unsafe { SendInput(all.len() as u32, all.as_ptr(), size_of::<INPUT>() as i32) };
    }

    /// Waits for Explorer to have done what was pressed.
    fn wait(done: impl Fn(&Desktops) -> bool) -> Result<Desktops, String> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(1500) {
            if let Some(d) = desktops().filter(&done) {
                return Ok(d);
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        Err("Windows did not switch desktops.".into())
    }

    fn go_to(target: usize) -> Result<(), String> {
        let mut at = desktops().ok_or("Can't read the desktops.")?.current;
        while at != target {
            press(&[VK_CONTROL, VK_LWIN, if target > at { VK_RIGHT } else { VK_LEFT }]);
            at = wait(|d| d.current != at)?.current;
        }
        Ok(())
    }

    fn start(programs: &[Program]) {
        let mut sys = sysinfo::System::new();
        sys.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
        let names: Vec<String> = sys.processes().values().map(|p| p.name().to_string_lossy().into_owned()).collect();
        for p in programs.iter().filter(|p| !is_running(&p.run, &names)) {
            if let Err(e) = std::process::Command::new(&p.run).args(&p.args).spawn() {
                eprintln!("deck: {}: {e}", p.run);
            }
        }
    }

    /// Goes to the coding desktop, making it the first time, and starts its programs. From there,
    /// goes back to the desktop it was called from.
    pub fn toggle_work(programs: &[Program]) -> Result<(), String> {
        static FROM: Mutex<Option<Id>> = Mutex::new(None);
        // Held throughout, so two quick presses can't steer against each other.
        let mut from = FROM.lock().map_err(|e| e.to_string())?;
        let d = desktops().ok_or("Can't read the desktops.")?;
        if d.on_code() {
            let back = from.and_then(|id| d.all.iter().position(|(i, _)| *i == id)).filter(|i| *i != d.current);
            return go_to(back.unwrap_or(if d.current == 0 { d.all.len() - 1 } else { 0 }));
        }
        *from = d.all.get(d.current).map(|(id, _)| *id);
        match d.code() {
            Some(i) => go_to(i)?,
            None => {
                press(&[VK_CONTROL, VK_LWIN, VK_D]);
                let made = wait(|n| n.all.len() > d.all.len())?;
                if let [(only, None)] = &d.all[..] {
                    set_name(only, FIRST);
                }
                if let Some((id, _)) = made.all.last() {
                    set_name(id, CODE);
                }
                go_to(made.all.len() - 1)?;
            }
        }
        // A window opens on the desktop that is up, so the switch has to have settled.
        std::thread::sleep(Duration::from_millis(400));
        start(programs);
        Ok(())
    }

    // ---------- clips ----------

    /// The NVIDIA app's own control program, which speaks MCP: a line of JSON each way.
    const CONTROL: &str = r"NVIDIA Corporation\NVIDIA App\McpServer\NvAppMcpServer.exe";

    /// Asks the NVIDIA app to do something with its capture. None when this version has no control
    /// program. Preferred to pressing its shortcuts, which don't arrive while some games have focus.
    fn control(arguments: serde_json::Value) -> Option<Result<(), String>> {
        use std::io::{BufRead, Write};
        use std::process::Stdio;
        let exe = std::path::PathBuf::from(std::env::var_os("ProgramFiles")?).join(CONTROL);
        if !exe.is_file() {
            return None;
        }
        let ask = || -> Result<(), String> {
            let mut child = crate::cmd(&exe.to_string_lossy()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
            let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let lines = stdout.map(std::io::BufReader::new).into_iter().flat_map(|r| r.lines().map_while(Result::ok));
                if let Some(answer) = lines.filter_map(|l| nvidia_answer(&l)).next() {
                    let _ = tx.send(answer);
                }
            });
            let sent = stdin.ok_or("no input".to_string()).and_then(|mut to| {
                let hello = serde_json::json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": { "name": "rig-doctor", "version": env!("CARGO_PKG_VERSION") } } });
                let ready = serde_json::json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
                let call = serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "nvapp_overlay_capture", "arguments": arguments } });
                to.write_all(format!("{hello}\n{ready}\n{call}\n").as_bytes()).map_err(|e| e.to_string())?;
                Ok(to)
            });
            // It ends when its input closes, answered or not, so the input stays open until then.
            let answer = sent.and_then(|_open| rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "The NVIDIA app did not answer.".to_string())?);
            let _ = child.kill();
            let _ = child.wait();
            answer
        };
        Some(ask())
    }

    /// Where the NVIDIA app keeps its capture settings: its own switch is read here, and its
    /// shortcuts, for a version without the control program.
    const NVIDIA: &str = r"Software\NVIDIA Corporation\Global\ShadowPlay\NVSPCAPS";
    const REPLAY_ON: &str = "{1B1D3DAA-601D-49E5-8508-81736CA28C6D}";

    fn number(value: &str) -> Option<u32> {
        Some(u32::from_le_bytes(read(NVIDIA, value, RRF_RT_REG_BINARY)?.try_into().ok()?))
    }

    fn shortcut(name: &str) -> Result<Vec<u16>, String> {
        let count = number(&format!("{name}HKeyCount")).unwrap_or(0).min(4);
        let keys: Vec<u16> = (0..count).filter_map(|i| number(&format!("{name}HKey{i}"))).map(|k| k as u16).collect();
        if keys.is_empty() { Err("That shortcut is off in the NVIDIA app.".into()) } else { Ok(keys) }
    }

    /// Whether Instant Replay is recording. None without the NVIDIA app.
    pub fn replay_on() -> Option<bool> {
        number(REPLAY_ON).map(|v| v != 0)
    }

    pub(super) fn set_replay(on: bool) -> Result<(), String> {
        match control(serde_json::json!({ "action": "toggle_instant_replay", "enable": on })) {
            Some(done) => done?,
            None => press(&shortcut("IRToggle")?),
        }
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(2500) {
            if replay_on() == Some(on) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err("The NVIDIA app did not switch Instant Replay.".into())
    }

    /// Saves the last moments, or starts Instant Replay when it is off, since until then there is
    /// nothing to save. Returns whether a clip was asked for.
    pub fn clip() -> Result<bool, String> {
        if replay_on().ok_or("The NVIDIA app is not here.")? {
            // It takes only so many requests in a few seconds. A clip can't wait, so then the shortcut.
            if !matches!(control(serde_json::json!({ "action": "save_instant_replay" })), Some(Ok(()))) {
                press(&shortcut("DVR")?);
            }
            return Ok(true);
        }
        set_replay(true).map(|_| false)
    }

    pub fn stop_replay() -> Result<(), String> {
        if replay_on() == Some(true) { set_replay(false) } else { Ok(()) }
    }

    /// Starts Instant Replay when a game opens and stops it when the game closes, for as long as the
    /// app is open.
    pub fn follow_games() {
        let mut auto = AutoClip::default();
        // What it should be, until it is: a switch that failed is tried again on the next look.
        let mut want = None;
        loop {
            want = auto.look(crate::panel::running_game().is_some()).or(want);
            if let Some(on) = want {
                if replay_on().is_none_or(|now| now == on) {
                    want = None;
                } else if let Err(e) = set_replay(on) {
                    eprintln!("deck: {e}");
                }
            }
            std::thread::sleep(Duration::from_secs(5));
        }
    }

    // ---------- microphones ----------

    /// Runs `f` with every microphone that is plugged in, each with its id.
    fn with_mics<T>(f: impl FnOnce(&[(String, IAudioEndpointVolume)]) -> windows::core::Result<T>) -> Result<T, String> {
        // SAFETY: COM is started on this thread before use and ended after the last interface is
        // dropped, which happens when `run` returns. Ids are freed as their contract asks.
        unsafe {
            let started = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            let run = || -> windows::core::Result<T> {
                let all: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let found = all.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
                let mut mics = Vec::new();
                for i in 0..found.GetCount()? {
                    let device = found.Item(i)?;
                    let id = device.GetId()?;
                    let name = id.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(id.0 as _));
                    mics.push((name, device.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)?));
                }
                f(&mics)
            };
            let out = run().map_err(|e| e.message().to_string());
            if started {
                CoUninitialize();
            }
            out
        }
    }

    /// Whether every microphone is muted. None when there is none.
    pub fn mic_muted() -> Option<bool> {
        with_mics(|mics| {
            for (_, m) in mics {
                // SAFETY: a live interface from `with_mics`.
                if !unsafe { m.GetMute() }?.as_bool() {
                    return Ok(Some(false));
                }
            }
            Ok((!mics.is_empty()).then_some(true))
        })
        .ok()
        .flatten()
    }

    /// Mutes every microphone, or gives back the ones the last press muted. A microphone that was
    /// already muted by hand stays muted.
    pub fn toggle_mic() -> Result<bool, String> {
        static MUTED: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let mut ours = MUTED.lock().map_err(|e| e.to_string())?;
        with_mics(|mics| {
            // SAFETY: live interfaces from `with_mics`; no event context is passed.
            unsafe {
                let mut open = Vec::new();
                for (id, m) in mics {
                    if !m.GetMute()?.as_bool() {
                        open.push((id, m));
                    }
                }
                if !open.is_empty() {
                    for (id, m) in open {
                        m.SetMute(true, std::ptr::null())?;
                        if !ours.contains(id) {
                            ours.push(id.clone());
                        }
                    }
                    return Ok(true);
                }
                // Nothing remembered (the app was restarted): give them all back.
                let known = mics.iter().any(|(id, _)| ours.contains(id));
                for (id, m) in mics {
                    if !known || ours.contains(id) {
                        m.SetMute(false, std::ptr::null())?;
                    }
                }
                ours.clear();
                Ok(false)
            }
        })
    }
}

#[cfg(not(windows))]
pub fn desktops() -> Option<Desktops> {
    None
}
#[cfg(not(windows))]
pub fn mic_muted() -> Option<bool> {
    None
}
#[cfg(not(windows))]
pub fn toggle_mic() -> Result<bool, String> {
    Err("Only on Windows.".into())
}
#[cfg(not(windows))]
pub fn replay_on() -> Option<bool> {
    None
}
#[cfg(not(windows))]
pub fn clip() -> Result<bool, String> {
    Err("Only on Windows.".into())
}
#[cfg(not(windows))]
pub fn follow_games() {}
#[cfg(not(windows))]
pub fn stop_replay() -> Result<(), String> {
    Err("Only on Windows.".into())
}
#[cfg(not(windows))]
pub fn toggle_work(_: &[Program]) -> Result<(), String> {
    Err("Only on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Id = [0x82, 0xF5, 0xC6, 0xAB, 0xB2, 0xA7, 0x46, 0x42, 0x85, 0x2A, 0xB8, 0x9C, 0xFD, 0x52, 0x54, 0x96];
    const B: Id = [7; 16];

    #[test]
    fn ids_are_spelled_as_the_registry_does() {
        assert_eq!(spell(&A), "{ABC6F582-A7B2-4246-852A-B89CFD525496}");
    }

    #[test]
    fn desktops_are_read_in_order_with_their_names() {
        let d = desktops_from(&[A, B].concat(), &B, |id| (*id == B).then(|| "code".into())).unwrap();
        assert_eq!((d.current, d.code(), d.on_code(), d.name().as_str()), (1, Some(1), true, "code"));
        let first = Desktops { current: 0, ..d };
        assert_eq!((first.on_code(), first.name().as_str()), (false, "Desktop 1"));
        assert_eq!(desktops_from(&A, &B, |_| None), None, "the one up is not in the list");
        assert_eq!(desktops_from(&A, &A, |_| Some(" ".into())).unwrap().all, [(A, None)], "a blank name is no name");
    }

    #[test]
    fn answers_from_the_nvidia_app() {
        assert_eq!(nvidia_answer(r#"{"jsonrpc":"2.0","id":1,"result":{"serverInfo":{}}}"#), None, "its hello");
        assert_eq!(nvidia_answer("starting"), None);
        assert_eq!(nvidia_answer(r#"{"id":2,"result":{"content":[{"type":"text","text":"I've turned Instant Replay on."}]}}"#), Some(Ok(())));
        assert_eq!(nvidia_answer(r#"{"id":2,"result":{"isError":true,"content":[{"type":"text","text":"No."}]}}"#), Some(Err("No.".into())));
        assert_eq!(nvidia_answer(r#"{"id":2,"error":{"code":-32602,"message":"Bad."}}"#), Some(Err("Bad.".into())));
    }

    /// Switches this PC's Instant Replay and puts it back: `cargo test real_replay -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore = "switches Instant Replay on this PC"]
    fn real_replay() {
        let was = win::replay_on().expect("the NVIDIA app");
        for on in [!was, was] {
            win::set_replay(on).unwrap();
            std::thread::sleep(std::time::Duration::from_secs(6));
            assert_eq!(win::replay_on(), Some(on));
        }
    }

    #[test]
    fn auto_clip_follows_games_opening_and_closing() {
        let mut auto = AutoClip::default();
        let mut look = |games: &[bool]| games.iter().map(|g| auto.look(*g)).collect::<Vec<_>>();
        assert_eq!(look(&[false, false]), [None, None], "no game at the start changes nothing");
        assert_eq!(look(&[true, true, true]), [None, Some(true), None], "once when it opens");
        assert_eq!(look(&[false, true, true]), [None, None, None], "a restart is the same game");
        assert_eq!(look(&[false, false, false]), [None, Some(false), None], "once when it closes");
    }

    #[test]
    fn a_running_program_is_known_by_its_file() {
        let names = ["Cursor.exe".to_string()];
        assert!(is_running("C:/Apps/cursor/cursor.exe", &names));
        assert!(!is_running(r"C:\Apps\Warp\warp.exe", &names));
    }

    /// Needs a signed-in desktop, so it is not one of the `live_os` tests CI runs.
    #[test]
    #[ignore]
    #[cfg(windows)]
    fn this_pc_reads_desktops_and_mics() {
        let d = desktops().expect("desktops");
        println!("{} of {}, mics muted: {:?}, replay on: {:?}, game: {:?}", d.name(), d.all.len(), mic_muted(), replay_on(), crate::panel::running_game());
        assert!(d.current < d.all.len());
    }
}
