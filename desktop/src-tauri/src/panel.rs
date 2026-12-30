//! The mini-screen panel: a second, borderless window that fills a small extra display (800x480
//! class) and shows what matters for whatever has focus on the main screen. A game in front gets
//! its network and hardware numbers; anything else gets the clock.
//!
//! Every number is measured on this machine: an ICMP echo each second to a fixed internet anchor,
//! CPU, memory and network counters from the OS, the GPU from `nvidia-smi`, and League's own
//! in-game ping from its match log. Nothing is estimated, and a number that can't be read is
//! absent rather than guessed.
//!
//! The window never takes focus (see `place`), so it can't pull a player out of a match.
//! Windows only for now: the foreground window and ICMP calls are Win32. Elsewhere `start` does
//! nothing and the window is never made.

use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::AppHandle;

/// The panel window's label, and the page it loads.
pub const LABEL: &str = "panel";
/// Its window title, which is also how a second copy of the app finds the first one's panel.
#[cfg_attr(not(windows), allow(dead_code))]
const TITLE: &str = "Rig Doctor Panel";
#[cfg_attr(not(windows), allow(dead_code))]
const PAGE: &str = "panel.html";

/// The internet anchors the line is measured against, one at a time. All anycast, so they answer
/// from nearby: they show the health of this line (spikes, loss, outages), not the distance to
/// any game server. When one stops answering the next is tried, so a network that drops echoes to
/// one of them isn't reported as an outage.
pub const ANCHORS: [[u8; 4]; 3] = [[1, 1, 1, 1], [8, 8, 8, 8], [9, 9, 9, 9]];
/// Unanswered echoes in a row before moving to the next anchor, and before the line reads as down.
const MISSES: usize = 5;
/// Seconds of ping history kept for the sparkline.
const HISTORY: usize = 120;
/// Seconds the averages, jitter and loss are taken over.
const WINDOW: usize = 60;
/// How far back the power page goes.
const POWER_SPAN_MS: u64 = 30 * 60_000;
/// A game stays "the game" this long after losing focus, so a glance at another window changes nothing.
#[cfg_attr(not(windows), allow(dead_code))]
const GAME_HOLD: Duration = Duration::from_secs(4);
/// Without a key, a mouse move or a deck press for this long, nobody is there.
const AFK: Duration = Duration::from_secs(5 * 60);
/// A display this size or smaller, and not the primary one, is taken to be the mini screen.
const MINI_MAX: (u32, u32) = (1280, 800);
/// An unknown fullscreen app counts as a game only while the GPU is at least this busy.
const GAME_GPU_PCT: u32 = 30;
/// What the mini screen listens for: a key asked for something else to be shown.
pub const LOOK: &str = "panel:look";

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Line {
    /// Dotted address the echoes go to.
    pub target: String,
    /// The newest echo, ms. None when it timed out.
    pub last_ms: Option<f64>,
    pub avg_ms: Option<f64>,
    /// Mean change between consecutive replies, ms.
    pub jitter_ms: Option<f64>,
    /// Share of echoes in the window that got no reply, 0 to 100.
    pub loss_pct: f64,
    /// False when the last `MISSES` echoes all went unanswered.
    pub online: bool,
    /// One entry a second, oldest first. None is a lost echo.
    pub history: Vec<Option<f64>>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Gpu {
    pub temp_c: u32,
    pub util_pct: u32,
    pub vram_used_gb: f64,
    pub vram_total_gb: f64,
    /// What the whole card draws. None when the card doesn't say.
    pub power_w: Option<f64>,
}

/// One power reading: when, in milliseconds since 1970, then the GPU's watts and the CPU's.
pub type Watts = (u64, Option<f64>, Option<f64>);

/// League's own numbers for the running match, from its netstats log (one line per 10 s).
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct InGame {
    pub ms: f64,
    pub jitter_ms: Option<f64>,
    pub loss_pct: f64,
    pub history: Vec<f64>,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Snapshot {
    /// "game" while a game has (or just had) focus, else "idle".
    pub mode: String,
    /// The game's display name in game mode.
    pub game: Option<String>,
    /// Whether that game is League, the one game whose in-game ping can be read.
    pub league: bool,
    /// The focused app's name, for the idle page.
    pub focus: Option<String>,
    pub line: Line,
    pub cpu_pct: f64,
    pub ram_used_gb: f64,
    pub ram_total_gb: f64,
    /// All the memory programs have asked for, and the most Windows can give out: RAM and page file
    /// together. Games crash when the first reaches the second, however much RAM looks free.
    pub commit_gb: f64,
    pub commit_limit_gb: f64,
    /// None when there is no NVIDIA GPU or its tool can't be run.
    pub gpu: Option<Gpu>,
    pub down_mbps: f64,
    pub up_mbps: f64,
    pub ingame: Option<InGame>,
    /// Set while Escape from Tarkov runs, in front or not.
    pub tarkov: Option<crate::tarkov::Tarkov>,
    /// What the Gunsmith quests want built. Sent only while its page is up.
    pub gunsmith: Option<crate::loadout::Bench>,
    /// Set while League runs and Voxren's companion answers.
    pub coach: Option<crate::coach::Coach>,
    /// The last screenshot chat. Its pictures are sent only while its page is up.
    pub chat: crate::chat::Chat,
    /// The last time a game crashed while the app ran.
    pub crash: Option<crate::crash::Crash>,
    /// The last half hour, oldest first. Sent only while the power page is up.
    pub power: Option<Vec<Watts>>,
    /// The chart Claude picked, or is picking.
    pub visual: crate::visual::Visual,
    /// The page a deck key is holding on screen, if it was asked for in the place the player is now:
    /// in the game, or out of it. None while the scene picks the page.
    pub hold: Option<Page>,
    pub scene: Scene,
    /// Seconds since the last sign of someone at the PC.
    pub idle_s: u64,
    /// Milliseconds since the sampler last finished a pass. Large means the numbers are stale.
    pub age_ms: u64,
}

/// What is going on at the PC. The mini screen and the deck both go by it, so they change together.
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Scene {
    /// Nothing being played.
    #[default]
    Desk,
    /// A game in front.
    Game,
    /// Tarkov in front, in a raid or between raids.
    Raid,
    Lobby,
    /// Tarkov running behind something else.
    Away,
    /// Nobody there.
    Afk,
}

/// `raid`: whether Tarkov is in a raid. None when it isn't running.
pub fn scene_of(snap: &Snapshot, raid: Option<bool>) -> Scene {
    let playing = snap.mode == "game";
    let tarkov = playing && snap.game.as_deref() == Some("Escape from Tarkov");
    let afk = snap.idle_s >= AFK.as_secs();
    match raid {
        Some(true) if tarkov => Scene::Raid,
        // Only the keyboard and mouse are seen, and other games can be played with a controller.
        _ if playing && !(tarkov && raid.is_some()) => Scene::Game,
        Some(true) => Scene::Away,
        _ if afk => Scene::Afk,
        Some(false) if tarkov => Scene::Lobby,
        Some(false) => Scene::Away,
        None => Scene::Desk,
    }
}

/// The panel's pages, in the order a deck key steps through them.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Page {
    #[default]
    Clock,
    Net,
    Sys,
    Raid,
    Quests,
    Items,
    Map,
    Quest,
    History,
    Kits,
    /// Kept when Tarkov closes, since a gun to build is planned outside it too.
    Gunsmith,
    Crash,
    Power,
    Visual,
    Call,
    Plan,
    Matchup,
    Chat,
}

impl Page {
    /// Whether the page is Voxren's coaching.
    pub fn coach(self) -> bool {
        matches!(self, Page::Call | Page::Plan | Page::Matchup)
    }

    /// Whether the page exists only while Tarkov runs.
    pub fn tarkov(self) -> bool {
        matches!(self, Page::Raid | Page::Quests | Page::Items | Page::Map | Page::Quest | Page::History | Page::Kits)
    }

    /// `builds`: whether there are guns to build and time for it. `coach`: what the coach has to
    /// show, if anything.
    pub fn next(self, tarkov: bool, builds: bool, coach: Option<&crate::coach::Coach>) -> Page {
        const COACH: [Page; 3] = [Page::Call, Page::Plan, Page::Matchup];
        let from = COACH.iter().position(|p| *p == self).map_or(0, |i| i + 1);
        let next = COACH[from..].iter().copied().find(|p| coach.is_some_and(|c| c.has(*p)));
        match self {
            Page::Clock => Page::Net,
            Page::Net => Page::Sys,
            Page::Sys => Page::Power,
            Page::Power if builds => Page::Gunsmith,
            Page::Power | Page::Gunsmith if tarkov => Page::Raid,
            Page::Power | Page::Gunsmith | Page::Call | Page::Plan => next.unwrap_or_default(),
            Page::Raid if tarkov => Page::Map,
            Page::Map | Page::Quest if tarkov => Page::Quests,
            Page::Quests if tarkov => Page::Items,
            Page::Items if tarkov => Page::Kits,
            Page::Kits if tarkov => Page::History,
            _ => Page::Clock,
        }
    }

    /// The page `next` would have come from. A page outside the round goes back to the clock.
    pub fn previous(self, tarkov: bool, builds: bool, coach: Option<&crate::coach::Coach>) -> Page {
        let mut page = Page::Clock;
        loop {
            match page.next(tarkov, builds, coach) {
                next if next == self => return page,
                Page::Clock => return Page::Clock,
                next => page = next,
            }
        }
    }
}

#[derive(Default)]
pub struct Panel {
    /// Set while the panel window is showing. The sampler idles otherwise.
    pub active: AtomicBool,
    snap: Mutex<Snapshot>,
    ticked: Mutex<Option<Instant>>,
    /// Set by a deck key (src/deck.rs); lasts until it is cleared or the app closes.
    pub hold: Mutex<Option<Page>>,
    /// Whether a game was in front when that page was asked for.
    pub hold_in_game: Mutex<bool>,
    /// The last deck press that asked for a page: a sign of someone there.
    pub pressed: Mutex<Option<Instant>>,
    /// The page the panel last said it was showing.
    pub shown: Mutex<Page>,
    /// The process id of the last game that had focus.
    pub playing: Mutex<Option<u32>>,
    pub crash: Mutex<Option<crate::crash::Crash>>,
    pub power: Mutex<VecDeque<Watts>>,
    pub visual: Mutex<crate::visual::Visual>,
    pub chat: Mutex<crate::chat::Chat>,
}

// ---------- pure parts ----------

/// Which anchor the next echo goes to. After `MISSES` unanswered echoes in a row it moves on to the
/// next one, so a network that drops echoes to one anchor still gets measured.
#[derive(Debug, PartialEq)]
pub struct Probe {
    anchors: Vec<[u8; 4]>,
    anchor: usize,
    misses: usize,
}

impl Default for Probe {
    fn default() -> Self {
        Probe::new(ANCHORS.to_vec())
    }
}

impl Probe {
    /// An empty list falls back to the built-in anchors.
    pub fn new(anchors: Vec<[u8; 4]>) -> Self {
        Probe { anchors: if anchors.is_empty() { ANCHORS.to_vec() } else { anchors }, anchor: 0, misses: 0 }
    }

    /// The anchors to use. A debug build reads `RIG_DOCTOR_PANEL_ANCHORS` ("240.0.0.1,240.0.0.2")
    /// so an outage can be rehearsed with real unanswered echoes, without pulling the cable.
    /// Release builds always use the built-in list.
    pub fn from_env() -> Self {
        let listed = if cfg!(debug_assertions) { std::env::var("RIG_DOCTOR_PANEL_ANCHORS").unwrap_or_default() } else { String::new() };
        Probe::new(listed.split(',').filter_map(|a| a.trim().parse::<std::net::Ipv4Addr>().ok()).map(|a| a.octets()).collect())
    }

    pub fn target(&self) -> [u8; 4] {
        self.anchors[self.anchor]
    }

    pub fn record(&mut self, replied: bool) {
        self.misses = if replied { 0 } else { self.misses + 1 };
        if self.misses >= MISSES {
            self.anchor = (self.anchor + 1) % self.anchors.len();
            self.misses = 0;
        }
    }
}

/// Averages over the newest `WINDOW` entries of a history that holds one echo a second.
pub fn line_stats(history: &[Option<f64>], anchor: [u8; 4]) -> Line {
    let recent = &history[history.len().saturating_sub(WINDOW)..];
    let replies: Vec<f64> = recent.iter().flatten().copied().collect();
    let avg = (!replies.is_empty()).then(|| replies.iter().sum::<f64>() / replies.len() as f64);
    let jitter = (replies.len() > 1).then(|| replies.windows(2).map(|w| (w[1] - w[0]).abs()).sum::<f64>() / (replies.len() - 1) as f64);
    let lost = recent.len() - replies.len();
    Line {
        target: std::net::Ipv4Addr::from(anchor).to_string(),
        last_ms: history.last().copied().flatten(),
        avg_ms: avg.map(round1),
        jitter_ms: jitter.map(round1),
        loss_pct: if recent.is_empty() { 0.0 } else { round1(lost as f64 * 100.0 / recent.len() as f64) },
        online: recent.is_empty() || recent.iter().rev().take(MISSES).any(Option::is_some),
        history: history.to_vec(),
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// A process name without its extension, lowercased: the key the lists below are written in.
fn stem(exe: &str) -> String {
    let s = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    s.strip_suffix(".exe").or_else(|| s.strip_suffix(".EXE")).unwrap_or(s).to_ascii_lowercase()
}

/// Apps that go fullscreen and work the GPU without being games.
const NOT_GAMES: &[&str] = &[
    "explorer", "chrome", "msedge", "firefox", "brave", "opera", "vivaldi", "arc", "vlc", "mpv", "mpc-hc64", "mpc-be64", "wmplayer", "obs64",
    "powerpnt", "code", "devenv", "windowsterminal", "searchhost", "shellexperiencehost", "startmenuexperiencehost", "lockapp", "steam",
    "steamwebhelper", "discord", "spotify", "claude", "zoom", "ms-teams", "teams", "photos", "taskmgr", "dwm", "riotclientservices",
    "riot client", "leagueclient", "leagueclientux", "battle.net", "epicgameslauncher", "rig-doctor-globe", "blender", "resolve", "premiere pro",
    "afterfx", "photoshop", "leagueclientuxrender", "bsglauncher", "losslessscaling",
];

/// Games recognised by process name, with the name to show. Anything else falls to the path and
/// fullscreen rules, so this list only has to cover names that would otherwise read badly.
const KNOWN_GAMES: &[(&str, &str)] = &[
    ("league of legends", "League of Legends"),
    ("cod", "Call of Duty"),
    ("valorant-win64-shipping", "VALORANT"),
    ("cs2", "Counter-Strike 2"),
    ("fortniteclient-win64-shipping", "Fortnite"),
    ("r5apex", "Apex Legends"),
    ("r5apex_dx12", "Apex Legends"),
    ("overwatch", "Overwatch"),
    ("rocketleague", "Rocket League"),
    ("dota2", "Dota 2"),
    ("gta5", "Grand Theft Auto V"),
    ("tslgame", "PUBG"),
    ("destiny2", "Destiny 2"),
    ("eldenring", "Elden Ring"),
    ("helldivers2", "Helldivers 2"),
    ("escapefromtarkov", "Escape from Tarkov"),
    ("escapefromtarkovarena", "Escape from Tarkov: Arena"),
];

/// Folders game launchers install into. A program running from one is a game.
const GAME_DIRS: &[&str] = &["\\steamapps\\common\\", "\\riot games\\", "\\epic games\\", "\\xboxgames\\", "\\call of duty\\", "\\gog galaxy\\games\\", "\\ea games\\", "\\ubisoft game launcher\\games\\", "\\battlestate games\\"];

/// Programs that ship in a game's folder and run beside it, or without it: crash handlers,
/// launchers and their helpers. Riot's sit in the tray all day, so counting them as "a game is
/// running" would hold an update forever.
fn is_support(name: &str) -> bool {
    ["crashhandler", "crashreport", "bootstrapper", "launcher", "helper", "updater", "installer", "service"].iter().any(|w| name.contains(w))
        || name.starts_with("riotclient")
        || name.starts_with("leagueclient")
}

/// Whether the focused program is a game. A known name or a launcher's install folder is enough.
/// Otherwise it has to be fullscreen and, when the GPU can be read, actually using it: that keeps
/// a fullscreen editor or document from counting.
pub fn is_game(exe: &str, path: Option<&str>, fullscreen: bool, gpu_util: Option<u32>) -> bool {
    let name = stem(exe);
    if NOT_GAMES.contains(&name.as_str()) || is_support(&name) {
        return false;
    }
    if KNOWN_GAMES.iter().any(|(k, _)| *k == name) || name.ends_with("-win64-shipping") {
        return true;
    }
    if path.map(str::to_ascii_lowercase).is_some_and(|p| GAME_DIRS.iter().any(|d| p.contains(d))) {
        return true;
    }
    fullscreen && gpu_util.is_none_or(|u| u >= GAME_GPU_PCT)
}

/// A game that is running right now, by its display name, whether or not it has focus. Judged by
/// name and install folder only: without a window to look at, "fullscreen" means nothing.
#[cfg(windows)]
pub fn running_game() -> Option<String> {
    win::programs().into_iter().find_map(|(pid, exe)| is_game(&exe, win::path_of(pid).as_deref(), false, None).then(|| game_name(&exe, "")))
}

/// Seconds since the keyboard or mouse was last used.
#[cfg(windows)]
fn input_idle_s() -> u64 {
    use windows_sys::Win32::System::SystemInformation::GetTickCount;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    let mut last = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: the struct is a live local that says its own size. Both counts wrap at the same point.
    unsafe {
        if GetLastInputInfo(&mut last) == 0 {
            return 0;
        }
        u64::from(GetTickCount().wrapping_sub(last.dwTime)) / 1000
    }
}

#[cfg(not(windows))]
fn input_idle_s() -> u64 {
    0
}

/// Whether the program with this process id still runs.
#[cfg(windows)]
pub fn running(pid: u32) -> bool {
    win::programs().iter().any(|(p, _)| *p == pid)
}

/// Where a running program was started from, by its file name. None when it isn't running.
#[cfg(windows)]
pub fn program_path(exe: &str) -> Option<String> {
    win::programs().into_iter().filter(|(_, name)| name.eq_ignore_ascii_case(exe)).find_map(|(pid, _)| win::path_of(pid))
}

#[cfg(not(windows))]
pub fn program_path(_: &str) -> Option<String> {
    None
}

#[cfg(not(windows))]
pub fn running_game() -> Option<String> {
    None
}

/// What to call a game on screen: its known name, else its window title, else its process name.
pub fn game_name(exe: &str, title: &str) -> String {
    let name = stem(exe);
    if let Some((_, shown)) = KNOWN_GAMES.iter().find(|(k, _)| *k == name) {
        return (*shown).to_string();
    }
    let title = title.trim();
    let pick = if title.is_empty() { exe.rsplit(['\\', '/']).next().unwrap_or(exe).trim_end_matches(".exe") } else { title };
    pick.chars().take(28).collect::<String>().trim_end().to_string()
}

/// The first GPU from `nvidia-smi --query-gpu=temperature.gpu,utilization.gpu,memory.used,memory.total,
/// power.draw --format=csv,noheader,nounits`: "66, 82, 9123, 24564, 366.41".
pub fn parse_gpu(text: &str) -> Option<Gpu> {
    let mut n = text.lines().next()?.split(',').map(|v| v.trim().parse::<f64>());
    let (temp, util, used, total) = (n.next()?.ok()?, n.next()?.ok()?, n.next()?.ok()?, n.next()?.ok()?);
    Some(Gpu { temp_c: temp as u32, util_pct: util as u32, vram_used_gb: round1(used / 1024.0), vram_total_gb: round1(total / 1024.0), power_w: n.next().and_then(Result::ok).map(round1) })
}

/// Which display is the mini screen: the smallest one that is not primary and no bigger than
/// `MINI_MAX`. Each entry is (width, height, primary) in pixels.
pub fn pick_monitor(monitors: &[(u32, u32, bool)]) -> Option<usize> {
    monitors
        .iter()
        .enumerate()
        .filter(|(_, (w, h, primary))| !primary && *w > 0 && *h > 0 && w.max(h) <= &MINI_MAX.0 && w.min(h) <= &MINI_MAX.1)
        .min_by_key(|(_, (w, h, _))| w * h)
        .map(|(i, _)| i)
}

/// League's live numbers from the match's netstats lines, newest last.
pub fn ingame_of(samples: &[crate::matches::NetSample]) -> Option<InGame> {
    let last = samples.last()?;
    let loss = if last.sent > 0 { last.lost as f64 * 100.0 / last.sent as f64 } else { 0.0 };
    Some(InGame {
        ms: round1(last.ms),
        jitter_ms: last.jitter_ms,
        loss_pct: round1(loss.min(100.0)),
        history: samples[samples.len().saturating_sub(HISTORY)..].iter().map(|s| s.ms).collect(),
    })
}

// ---------- the command ----------

/// The newest snapshot, with its age and any held page filled in.
pub fn read(panel: &Panel) -> Result<Snapshot, String> {
    let mut snap = panel.snap.lock().map_err(|e| e.to_string())?.clone();
    snap.age_ms = panel.ticked.lock().map_err(|e| e.to_string())?.map_or(u64::MAX, |t| t.elapsed().as_millis() as u64);
    let in_game = *panel.hold_in_game.lock().map_err(|e| e.to_string())?;
    snap.hold = panel.hold.lock().map_err(|e| e.to_string())?.filter(|_| in_game == (snap.mode == "game"));
    snap.visual = panel.visual.lock().map_err(|e| e.to_string())?.clone();
    snap.chat = panel.chat.lock().map_err(|e| e.to_string())?.clone();
    let pressed = panel.pressed.lock().map_err(|e| e.to_string())?.map_or(u64::MAX, |t| t.elapsed().as_secs());
    snap.idle_s = input_idle_s().min(pressed);
    snap.crash = panel.crash.lock().map_err(|e| e.to_string())?.clone();
    Ok(snap)
}

#[tauri::command]
pub async fn panel_snapshot(app: AppHandle, shown: Option<Page>) -> Result<Snapshot, String> {
    use tauri::Manager;
    let panel = app.state::<Arc<Panel>>().inner().clone();
    if let Some(page) = shown {
        *panel.shown.lock().map_err(|e| e.to_string())? = page;
        let mut visual = panel.visual.lock().map_err(|e| e.to_string())?;
        visual.seen |= page == Page::Visual && !visual.busy;
        let mut chat = panel.chat.lock().map_err(|e| e.to_string())?;
        chat.seen |= page == Page::Chat && !chat.busy;
    }
    let mut snap = read(&panel)?;
    snap.tarkov = app.state::<Arc<crate::tarkov::Watch>>().now();
    if [shown, snap.hold].contains(&Some(Page::Gunsmith)) {
        snap.gunsmith = Some(app.state::<Arc<crate::loadout::Store>>().bench());
    }
    let coach = app.state::<Arc<crate::coach::Watch>>();
    if shown == Some(Page::Call) {
        coach.looked();
    }
    snap.coach = coach.now();
    if [shown, snap.hold].contains(&Some(Page::Power)) {
        snap.power = Some(panel.power.lock().map_err(|e| e.to_string())?.iter().copied().collect());
    }
    if ![shown, snap.hold].contains(&Some(Page::Chat)) {
        snap.chat.shots.clear();
    }
    snap.scene = scene_of(&snap, snap.tarkov.as_ref().map(|t| t.raid.is_some()));
    if snap.mode == "game" && snap.league {
        let dir = crate::app_dir(&app);
        snap.ingame = crate::relay::blocking(move || Ok(crate::matches::live(&dir))).await?.and_then(|m| ingame_of(&m.samples));
    }
    Ok(snap)
}

// ---------- starting with Windows ----------

#[cfg_attr(not(windows), allow(dead_code))]
const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg_attr(not(windows), allow(dead_code))]
const RUN_NAME: &str = "Rig Doctor Globe";
/// The flag the login entry starts the app with: the main window opens minimized, so signing in
/// brings up the panel and nothing else.
pub const BACKGROUND_FLAG: &str = "--background";

/// The command line Windows runs at sign-in.
pub fn run_value(exe: &str) -> String {
    format!("\"{exe}\" {BACKGROUND_FLAG}")
}

#[cfg(windows)]
fn reg(args: &[&str]) -> Result<bool, String> {
    crate::cmd("reg").args(args).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().map(|s| s.success()).map_err(|e| format!("reg: {e}"))
}

/// Whether the app is set to start at sign-in.
#[cfg(windows)]
pub fn autostart() -> Result<bool, String> {
    reg(&["query", RUN_KEY, "/v", RUN_NAME])
}

/// Turns starting at sign-in on or off, for this Windows user only (no admin). Only an installed
/// or release build can be registered: a debug build needs the dev server and would open blank.
#[cfg(windows)]
pub fn set_autostart(on: bool) -> Result<(), String> {
    if !on {
        // Deleting a value that isn't there is already the wanted state.
        return if autostart()? { reg(&["delete", RUN_KEY, "/v", RUN_NAME, "/f"]).map(|_| ()) } else { Ok(()) };
    }
    if cfg!(debug_assertions) {
        return Err("A dev build can't start with Windows. Install the app first.".into());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    match reg(&["add", RUN_KEY, "/v", RUN_NAME, "/t", "REG_SZ", "/d", &run_value(&exe.to_string_lossy()), "/f"])? {
        true => Ok(()),
        false => Err("Windows refused the startup entry.".into()),
    }
}

/// What the app's Mini screen section shows.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// False where the panel isn't built: every OS but Windows.
    pub supported: bool,
    /// A small extra display is plugged in and the panel is on it.
    pub display: bool,
    /// Windows starts the app at sign-in.
    pub autostart: bool,
    /// False in a dev build, which can't be started at sign-in.
    pub can_autostart: bool,
}

#[cfg(windows)]
fn status(panel: &Panel) -> Result<Status, String> {
    Ok(Status { supported: true, display: panel.active.load(std::sync::atomic::Ordering::Relaxed), autostart: autostart()?, can_autostart: !cfg!(debug_assertions) })
}

#[cfg(not(windows))]
fn status(_: &Panel) -> Result<Status, String> {
    Ok(Status::default())
}

#[tauri::command]
pub async fn panel_status(app: AppHandle) -> Result<Status, String> {
    use tauri::Manager;
    let panel = app.state::<Arc<Panel>>().inner().clone();
    crate::relay::blocking(move || status(&panel)).await
}

/// Turns starting with Windows on or off and answers with the state it is in afterwards.
#[tauri::command]
pub async fn panel_set_autostart(app: AppHandle, on: bool) -> Result<Status, String> {
    use tauri::Manager;
    let panel = app.state::<Arc<Panel>>().inner().clone();
    crate::relay::blocking(move || {
        #[cfg(windows)]
        set_autostart(on)?;
        #[cfg(not(windows))]
        let _ = on;
        status(&panel)
    })
    .await
}

/// Registers the panel's state and, on Windows, starts measuring and keeps the window on the mini
/// screen for as long as one is plugged in.
pub fn start(app: &AppHandle) {
    use tauri::Manager;
    let panel = Arc::new(Panel::default());
    app.manage(panel.clone());
    #[cfg(windows)]
    {
        let sampler = panel.clone();
        std::thread::spawn(move || win::sample_loop(sampler));
        let crashes = panel.clone();
        std::thread::spawn(move || crate::crash::follow(crashes));
        let app = app.clone();
        std::thread::spawn(move || loop {
            if let Err(e) = place(&app, &panel) {
                eprintln!("panel: {e}");
            }
            std::thread::sleep(Duration::from_secs(3));
        });
    }
}

/// One pass of keeping the window where it belongs: made and shown on the mini screen when there
/// is one, moved when the displays are rearranged, hidden when it is unplugged.
#[cfg(windows)]
fn place(app: &AppHandle, panel: &Panel) -> tauri::Result<()> {
    use std::sync::atomic::Ordering;
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
    // Monitors are read through the main window. Without it the app is on its way out.
    let Some(main) = app.get_webview_window("main") else { return Ok(()) };
    let monitors = main.available_monitors()?;
    let primary = main.primary_monitor()?;
    let specs: Vec<(u32, u32, bool)> =
        monitors.iter().map(|m| (m.size().width, m.size().height, primary.as_ref().is_some_and(|p| p.position() == m.position() && p.size() == m.size()))).collect();
    let target = pick_monitor(&specs).map(|i| &monitors[i]);
    let window = app.get_webview_window(LABEL);
    let Some(mini) = target else {
        panel.active.store(false, Ordering::Relaxed);
        // Hidden the same way it is shown, straight through Win32: the window library doesn't
        // know the panel was shown behind its back, and its own hide does nothing.
        if let Some(w) = window {
            win::hide(w.hwnd()?.0 as isize);
        }
        return Ok(());
    };
    let w = match window {
        Some(w) => w,
        // A second copy of the app (say, opened by hand after the one that started with Windows)
        // leaves the screen to the first.
        None if win::panel_of_another_process() => {
            panel.active.store(false, Ordering::Relaxed);
            return Ok(());
        }
        None => {
            // Making a webview can hand it the keyboard. Whoever had it gets it straight back, so
            // the panel appearing never pulls a player out of a match.
            let had_focus = win::foreground_window();
            let w = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App(PAGE.into()))
                .title(TITLE)
                .decorations(false)
                .resizable(false)
                .shadow(false)
                .skip_taskbar(true)
                .focused(false)
                .focusable(false)
                .visible(false)
                .background_color(tauri::webview::Color(0, 0, 0, 255))
                .build()?;
            win::never_activate(w.hwnd()?.0 as isize, had_focus);
            w
        }
    };
    // Position, size, topmost and visible in one call that cannot activate the window. Repeated
    // every pass: the taskbar on that display is topmost too and can come back over the panel.
    win::cover(w.hwnd()?.0 as isize, mini.position().x, mini.position().y, mini.size().width, mini.size().height);
    panel.active.store(true, Ordering::Relaxed);
    Ok(())
}

// ---------- Windows: measuring ----------

#[cfg(windows)]
mod win {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::sync::atomic::Ordering;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    use windows_sys::Win32::System::Performance::{
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    };
    use windows_sys::Win32::System::ProcessStatus::{K32GetPerformanceInfo, PERFORMANCE_INFORMATION};
    use windows_sys::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};

    #[repr(C)]
    #[derive(Default, Clone, Copy)]
    struct Rect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct MonitorInfo {
        size: u32,
        monitor: Rect,
        work: Rect,
        flags: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> isize;
        fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
        fn GetWindowTextW(hwnd: isize, text: *mut u16, max: i32) -> i32;
        fn GetWindowRect(hwnd: isize, rect: *mut Rect) -> i32;
        fn GetWindowLongW(hwnd: isize, index: i32) -> i32;
        fn MonitorFromWindow(hwnd: isize, flags: u32) -> isize;
        fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> i32;
    }

    #[link(name = "iphlpapi")]
    extern "system" {
        fn IcmpCreateFile() -> isize;
        fn IcmpCloseHandle(handle: isize) -> i32;
        fn IcmpSendEcho(handle: isize, dest: u32, data: *const c_void, size: u16, options: *const c_void, reply: *mut c_void, reply_size: u32, timeout_ms: u32) -> u32;
    }

    #[link(name = "user32")]
    extern "system" {
        fn SetWindowPos(hwnd: isize, after: isize, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
        fn GetWindowLongPtrW(hwnd: isize, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
        fn SetForegroundWindow(hwnd: isize) -> i32;
    }

    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_NOACTIVATE: isize = 0x0800_0000;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const HWND_TOPMOST: isize = -1;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_SHOWWINDOW: u32 = 0x0040;

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> isize;
    }

    /// True when a panel window exists that this process didn't make.
    pub fn panel_of_another_process() -> bool {
        let title: Vec<u16> = TITLE.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: the title is a live, NUL-terminated buffer; the out-pointer is a live local.
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            let mut pid = 0u32;
            hwnd != 0 && GetWindowThreadProcessId(hwnd, &mut pid) != 0 && pid != std::process::id()
        }
    }

    pub fn foreground_window() -> isize {
        // SAFETY: no arguments.
        unsafe { GetForegroundWindow() }
    }

    /// Marks the panel as a window clicks can't activate and Alt-Tab doesn't list, and returns
    /// focus to `had_focus` if making the panel took it.
    pub fn never_activate(hwnd: isize, had_focus: isize) {
        // SAFETY: `hwnd` is the panel's own live window; `had_focus` is only handed back to the
        // API that returned it, which ignores a window that has since closed.
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, GetWindowLongPtrW(hwnd, GWL_EXSTYLE) | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW);
            if had_focus != 0 && had_focus != hwnd && GetForegroundWindow() == hwnd {
                SetForegroundWindow(had_focus);
            }
        }
    }

    /// Puts the panel over a whole display, above the taskbar, shown, without activating it.
    pub fn cover(hwnd: isize, x: i32, y: i32, w: u32, h: u32) {
        // SAFETY: `hwnd` is the panel's own live window.
        unsafe { SetWindowPos(hwnd, HWND_TOPMOST, x, y, w as i32, h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW) };
    }

    #[link(name = "user32")]
    extern "system" {
        fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
    }

    /// Takes the panel off screen. Harmless when it is already hidden.
    pub fn hide(hwnd: isize) {
        // SAFETY: `hwnd` is the panel's own live window. 0 is SW_HIDE.
        unsafe { ShowWindow(hwnd, 0) };
    }

    const GWL_STYLE: i32 = -16;
    const WS_CAPTION: i32 = 0x00C0_0000;
    const MONITOR_DEFAULTTONEAREST: u32 = 2;

    /// An ICMP handle: echoes without spawning `ping` and without admin.
    struct Icmp(isize);

    impl Icmp {
        fn open() -> Option<Icmp> {
            // SAFETY: no arguments; the handle is checked before use and closed on drop.
            let h = unsafe { IcmpCreateFile() };
            (h != -1 && h != 0).then_some(Icmp(h))
        }

        /// Round trip in ms, or None on a timeout or error. The API reports whole milliseconds.
        fn echo(&self, addr: [u8; 4], timeout_ms: u32) -> Option<f64> {
            let data = [0u8; 32];
            // ICMP_ECHO_REPLY (40 bytes on 64-bit) + the echoed data + 8 bytes the API asks for.
            // u64 storage keeps it aligned for the struct's pointer fields.
            let mut reply = [0u64; 16];
            // SAFETY: both buffers outlive the call and their true sizes are passed.
            let n = unsafe {
                IcmpSendEcho(self.0, u32::from_ne_bytes(addr), data.as_ptr().cast(), data.len() as u16, std::ptr::null(), reply.as_mut_ptr().cast(), std::mem::size_of_val(&reply) as u32, timeout_ms)
            };
            // Layout: Address u32, Status u32, RoundTripTime u32. Status 0 is success.
            let status = (reply[0] >> 32) as u32;
            let rtt = reply[1] as u32;
            (n > 0 && status == 0).then_some(rtt as f64)
        }
    }

    impl Drop for Icmp {
        fn drop(&mut self) {
            // SAFETY: the handle came from IcmpCreateFile and is closed once.
            unsafe { IcmpCloseHandle(self.0) };
        }
    }

    struct Foreground {
        pid: u32,
        title: String,
        fullscreen: bool,
    }

    /// The window that has input focus. Fullscreen means it has no title bar and covers its whole
    /// display, which is true for exclusive and borderless games alike.
    fn foreground() -> Option<Foreground> {
        // SAFETY: every out-pointer is a live local of the type the call writes, and the handle is
        // only passed back to the same API that returned it.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd == 0 {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid == 0 {
                return None;
            }
            let mut text = [0u16; 256];
            let len = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32).clamp(0, text.len() as i32) as usize;
            let mut rect = Rect::default();
            let mut info = MonitorInfo { size: std::mem::size_of::<MonitorInfo>() as u32, ..Default::default() };
            let covers = GetWindowRect(hwnd, &mut rect) != 0
                && GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) != 0
                && rect.left <= info.monitor.left
                && rect.top <= info.monitor.top
                && rect.right >= info.monitor.right
                && rect.bottom >= info.monitor.bottom;
            let captioned = GetWindowLongW(hwnd, GWL_STYLE) & WS_CAPTION == WS_CAPTION;
            Some(Foreground { pid, title: String::from_utf16_lossy(&text[..len]), fullscreen: covers && !captioned })
        }
    }

    /// Every running program's id and file name. The list comes from Windows, so nothing on it is
    /// opened: a game's anti-cheat has no reason to notice.
    pub fn programs() -> Vec<(u32, String)> {
        let mut all = Vec::new();
        // SAFETY: the entry is a live local that says its own size, and the handle is checked before
        // use and closed once.
        unsafe {
            let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if list == INVALID_HANDLE_VALUE {
                return all;
            }
            let mut p = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
            let mut more = Process32FirstW(list, &mut p) != 0;
            while more {
                let len = p.szExeFile.iter().position(|c| *c == 0).unwrap_or(p.szExeFile.len());
                all.push((p.th32ProcessID, String::from_utf16_lossy(&p.szExeFile[..len])));
                more = Process32NextW(list, &mut p) != 0;
            }
            CloseHandle(list);
        }
        all
    }

    /// The file a program was started from. Asks only for the right to its name, never to its memory.
    pub fn path_of(pid: u32) -> Option<String> {
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        // SAFETY: the handle is checked before use and closed once, and `len` is the buffer's length.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, path.as_mut_ptr(), &mut len) != 0;
            CloseHandle(h);
            ok.then(|| String::from_utf16_lossy(&path[..len as usize]))
        }
    }

    /// Memory asked for and the most there is to give, in bytes.
    fn commit() -> (f64, f64) {
        let size = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
        // SAFETY: the struct is plain numbers, a live local, and the call is told its size.
        unsafe {
            let mut p: PERFORMANCE_INFORMATION = std::mem::zeroed();
            K32GetPerformanceInfo(&mut p, size);
            ((p.CommitTotal * p.PageSize) as f64, (p.CommitLimit * p.PageSize) as f64)
        }
    }

    /// The processor's own energy counter, which Windows passes on without administrator rights.
    struct CpuPower {
        query: PDH_HQUERY,
        counter: PDH_HCOUNTER,
    }

    impl CpuPower {
        fn open() -> Option<CpuPower> {
            let path: Vec<u16> = "\\Energy Meter(RAPL_Package0_PKG)\\Power\0".encode_utf16().collect();
            let mut c = CpuPower { query: std::ptr::null_mut(), counter: std::ptr::null_mut() };
            // SAFETY: the out-pointers are live fields and the path ends in a zero. `drop` closes the query.
            unsafe {
                if PdhOpenQueryW(std::ptr::null(), 0, &mut c.query) != 0 {
                    return None;
                }
                // The first reading only starts the count.
                (PdhAddEnglishCounterW(c.query, path.as_ptr(), 0, &mut c.counter) == 0 && PdhCollectQueryData(c.query) == 0).then_some(c)
            }
        }

        /// Average watts since the last reading.
        fn watts(&self) -> Option<f64> {
            // SAFETY: a query and counter that `open` made, and a live local for the value. A double was
            // asked for, so that is the field that is filled in.
            unsafe {
                let mut v: PDH_FMT_COUNTERVALUE = std::mem::zeroed();
                let ok = PdhCollectQueryData(self.query) == 0 && PdhGetFormattedCounterValue(self.counter, PDH_FMT_DOUBLE, std::ptr::null_mut(), &mut v) == 0;
                // The counter is in milliwatts.
                (ok && v.CStatus == 0).then(|| round1(v.Anonymous.doubleValue / 1000.0)).filter(|w| *w > 0.0)
            }
        }
    }

    impl Drop for CpuPower {
        fn drop(&mut self) {
            if !self.query.is_null() {
                // SAFETY: opened by `open`, and closed once.
                unsafe { PdhCloseQuery(self.query) };
            }
        }
    }

    fn read_gpu() -> Option<Gpu> {
        let text = crate::run_capture("nvidia-smi", &["--query-gpu=temperature.gpu,utilization.gpu,memory.used,memory.total,power.draw", "--format=csv,noheader,nounits"]).ok()?;
        parse_gpu(&text)
    }

    #[cfg(test)]
    pub fn echo_for_test(alive: [u8; 4], dead: [u8; 4]) -> (Option<f64>, Option<f64>) {
        let icmp = Icmp::open().expect("ICMP handle");
        (icmp.echo(alive, 1000), icmp.echo(dead, 400))
    }

    #[cfg(test)]
    pub fn probe_for_test() {
        if let Some(f) = foreground() {
            assert!(f.pid != 0);
        }
        if let Some(p) = CpuPower::open() {
            std::thread::sleep(Duration::from_millis(500));
            println!("CPU {:?} W, GPU {:?}", p.watts(), read_gpu().and_then(|g| g.power_w));
        }
        if let Some(g) = read_gpu() {
            assert!(g.vram_total_gb > 0.0);
        }
    }

    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

    /// Measures once a second while the panel is showing and keeps the newest snapshot ready.
    pub fn sample_loop(panel: Arc<Panel>) {
        let icmp = Icmp::open();
        let cpu_power = CpuPower::open();
        let me = std::process::id();
        let mut sys = sysinfo::System::new();
        let mut nets = sysinfo::Networks::new_with_refreshed_list();
        let mut net_read = Instant::now();
        let mut history: VecDeque<Option<f64>> = VecDeque::with_capacity(HISTORY);
        let mut gpu: Option<Gpu> = None;
        let mut gpu_next = Instant::now();
        // Programs already judged to be games: a menu or loading screen with an idle GPU stays one.
        let mut games: HashSet<u32> = HashSet::new();
        let mut last_game: Option<(String, bool, Instant)> = None;
        let mut tick = 0u64;
        let mut probe = Probe::from_env();
        loop {
            let started = Instant::now();
            if !panel.active.load(Ordering::Relaxed) {
                // Nothing to show it on. Drop the history so a later view doesn't start with a gap.
                history.clear();
                *panel.ticked.lock().unwrap() = None;
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
            if history.len() == HISTORY {
                history.pop_front();
            }
            // Without an ICMP handle there is nothing to measure with: the line stays unknown
            // (dashes) rather than reading as down.
            if let Some(icmp) = &icmp {
                let reply = icmp.echo(probe.target(), 1000);
                history.push_back(reply);
                probe.record(reply.is_some());
            }

            sys.refresh_cpu_usage();
            sys.refresh_memory();
            nets.refresh(true);
            let secs = net_read.elapsed().as_secs_f64().max(0.001);
            net_read = Instant::now();
            // The busiest adapter, not the sum: a VPN's adapter repeats the physical one's bytes.
            let (down, up) = nets.iter().map(|(_, n)| (n.received(), n.transmitted())).max_by_key(|(d, u)| d + u).unwrap_or((0, 0));

            // nvidia-smi costs a process start, so every third second is enough. When it can't be
            // run at all (no NVIDIA GPU), look again once a minute instead.
            if tick % 3 == 0 && Instant::now() >= gpu_next {
                gpu = read_gpu();
                if gpu.is_none() {
                    gpu_next = Instant::now() + Duration::from_secs(60);
                }
            }

            if tick % 3 == 0 {
                let reading = (gpu.as_ref().and_then(|g| g.power_w), cpu_power.as_ref().and_then(CpuPower::watts));
                if reading != (None, None) {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
                    let mut power = panel.power.lock().unwrap();
                    power.push_back((now, reading.0, reading.1));
                    while power.front().is_some_and(|(at, ..)| now.saturating_sub(*at) > POWER_SPAN_MS) {
                        power.pop_front();
                    }
                }
            }

            let mut focus = None;
            if let Some(fg) = foreground().filter(|f| f.pid != me) {
                let path = path_of(fg.pid);
                // Without a path its name is still on Windows' own list.
                let exe = match &path {
                    Some(p) => p.rsplit('\\').next().map(str::to_string),
                    None => programs().into_iter().find(|(pid, _)| *pid == fg.pid).map(|(_, name)| name),
                };
                if let Some(exe) = exe {
                    if games.contains(&fg.pid) || is_game(&exe, path.as_deref(), fg.fullscreen, gpu.as_ref().map(|g| g.util_pct)) {
                        if games.len() > 64 {
                            games.clear();
                        }
                        games.insert(fg.pid);
                        *panel.playing.lock().unwrap() = Some(fg.pid);
                        last_game = Some((game_name(&exe, &fg.title), crate::platform::is_league_game(&exe), Instant::now()));
                    }
                    focus = Some(exe.trim_end_matches(".exe").to_string());
                }
            }
            let game = last_game.as_ref().filter(|(_, _, seen)| seen.elapsed() < GAME_HOLD);

            let (commit, commit_limit) = commit();
            let snap = Snapshot {
                mode: if game.is_some() { "game" } else { "idle" }.into(),
                game: game.map(|(name, _, _)| name.clone()),
                league: game.is_some_and(|(_, league, _)| *league),
                focus,
                line: line_stats(history.make_contiguous(), probe.target()),
                cpu_pct: round1(sys.global_cpu_usage() as f64),
                ram_used_gb: round1(sys.used_memory() as f64 / GIB),
                ram_total_gb: round1(sys.total_memory() as f64 / GIB),
                commit_gb: round1(commit / GIB),
                commit_limit_gb: round1(commit_limit / GIB),
                gpu: gpu.clone(),
                down_mbps: round1(down as f64 * 8.0 / 1e6 / secs),
                up_mbps: round1(up as f64 * 8.0 / 1e6 / secs),
                ingame: None,
                gunsmith: None,
                tarkov: None,
                coach: None,
                chat: Default::default(),
                crash: None,
                power: None,
                visual: Default::default(),
                hold: None,
                scene: Scene::Desk,
                idle_s: 0,
                age_ms: 0,
            };
            *panel.snap.lock().unwrap() = snap;
            *panel.ticked.lock().unwrap() = Some(Instant::now());
            tick += 1;
            std::thread::sleep(Duration::from_secs(1).saturating_sub(started.elapsed()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_next_cycles() {
        let from = |mut p: Page, tarkov: bool, n: usize| std::iter::repeat_with(move || { p = p.next(tarkov, tarkov, None); p }).take(n).collect::<Vec<_>>();
        assert_eq!(from(Page::Clock, false, 4), [Page::Net, Page::Sys, Page::Power, Page::Clock]);
        assert_eq!(from(Page::Clock, true, 11), [Page::Net, Page::Sys, Page::Power, Page::Gunsmith, Page::Raid, Page::Map, Page::Quests, Page::Items, Page::Kits, Page::History, Page::Clock]);
        assert_eq!(Page::Power.next(false, true, None), Page::Gunsmith, "with the game closed too");
        assert_eq!(Page::Gunsmith.next(false, true, None), Page::Clock);
        assert_eq!(Page::Power.next(true, false, None), Page::Raid);
        assert_eq!(Page::Quests.next(false, false, None), Page::Clock, "the game closed while its page was up");
        for tarkov in [false, true] {
            for page in from(Page::Clock, tarkov, 11) {
                assert_eq!(page.next(tarkov, tarkov, None).previous(tarkov, tarkov, None), page);
            }
        }
        for page in [Page::Crash, Page::Quest] {
            assert_eq!(page.previous(true, true, None), Page::Clock);
        }
    }

    #[cfg(windows)]
    #[test]
    fn programs_and_their_paths() {
        let me = std::process::id();
        let (_, name) = win::programs().into_iter().find(|(pid, _)| *pid == me).expect("this test is running");
        assert!(program_path(&name).unwrap().ends_with(&name));
        assert_eq!(program_path("no-such-program.exe"), None);
    }

    #[test]
    fn read_carries_the_hold() {
        let panel = Panel::default();
        assert_eq!(read(&panel).unwrap().hold, None);
        *panel.hold.lock().unwrap() = Some(Page::Net);
        assert_eq!(serde_json::to_value(read(&panel).unwrap()).unwrap()["hold"], "net");
    }

    #[test]
    fn a_held_page_waits_for_its_place() {
        let panel = Panel::default();
        *panel.hold.lock().unwrap() = Some(Page::Map);
        *panel.hold_in_game.lock().unwrap() = true;
        assert_eq!(read(&panel).unwrap().hold, None, "held in the game, and it isn't in front");
        panel.snap.lock().unwrap().mode = "game".into();
        assert_eq!(read(&panel).unwrap().hold, Some(Page::Map));
    }

    #[test]
    fn scenes() {
        let s = |game: Option<&str>, idle_s, raid| scene_of(&Snapshot { mode: if game.is_some() { "game" } else { "idle" }.into(), game: game.map(Into::into), idle_s, ..Default::default() }, raid);
        let tarkov = Some("Escape from Tarkov");
        assert_eq!(s(None, 0, None), Scene::Desk);
        assert_eq!(s(None, 300, None), Scene::Afk);
        assert_eq!(s(Some("VALORANT"), 900, None), Scene::Game, "a controller isn't seen");
        assert_eq!(s(Some("VALORANT"), 0, Some(true)), Scene::Game, "with Tarkov behind it");
        assert_eq!(s(tarkov, 900, Some(true)), Scene::Raid, "sitting still in a raid");
        assert_eq!(s(tarkov, 0, Some(false)), Scene::Lobby);
        assert_eq!(s(tarkov, 300, Some(false)), Scene::Afk);
        assert_eq!(s(None, 900, Some(true)), Scene::Away, "the raid goes on");
        assert_eq!(s(None, 0, Some(false)), Scene::Away);
        assert_eq!(s(None, 300, Some(false)), Scene::Afk);
    }

    #[test]
    fn line_stats_over_replies_and_losses() {
        let l = line_stats(&[Some(30.0), Some(34.0), None, Some(32.0)], ANCHORS[0]);
        assert_eq!(l.last_ms, Some(32.0));
        assert_eq!(l.avg_ms, Some(32.0));
        // |34-30| and |32-34| over the replies only: a lost echo is loss, not jitter.
        assert_eq!(l.jitter_ms, Some(3.0));
        assert_eq!(l.loss_pct, 25.0);
        assert!(l.online);
        assert_eq!(l.target, "1.1.1.1");
    }

    #[test]
    fn line_is_offline_after_five_straight_losses_and_calm_when_empty() {
        let mut h = vec![Some(30.0); 10];
        h.extend([None; 5]);
        let l = line_stats(&h, ANCHORS[1]);
        assert_eq!(l.target, "8.8.8.8");
        assert!(!l.online);
        assert_eq!(l.last_ms, None);
        assert_eq!(l.avg_ms, Some(30.0));
        // Before the first echo there is nothing to call an outage.
        let empty = line_stats(&[], ANCHORS[0]);
        assert!(empty.online);
        assert_eq!((empty.avg_ms, empty.jitter_ms, empty.loss_pct), (None, None, 0.0));
    }

    #[test]
    fn line_stats_only_count_the_last_minute() {
        let mut h = vec![None; 60];
        h.extend(vec![Some(20.0); 60]);
        let l = line_stats(&h, ANCHORS[0]);
        assert_eq!(l.loss_pct, 0.0);
        assert_eq!(l.history.len(), 120);
    }

    #[test]
    fn probe_moves_on_after_five_straight_misses() {
        let mut p = Probe::default();
        assert_eq!(p.target(), [1, 1, 1, 1]);
        for replied in [false, false, false, false, true, false, false, false, false] {
            p.record(replied);
        }
        // Four misses, a reply, four more: never five in a row.
        assert_eq!(p.target(), [1, 1, 1, 1]);
        p.record(false);
        assert_eq!(p.target(), [8, 8, 8, 8]);
        for _ in 0..10 {
            p.record(false);
        }
        // Past the last anchor it starts over.
        assert_eq!(p.target(), [1, 1, 1, 1]);
        // A custom list is used as given; an empty one means the built-in anchors.
        assert_eq!(Probe::new(vec![[240, 0, 0, 1]]).target(), [240, 0, 0, 1]);
        assert_eq!(Probe::new(vec![]), Probe::default());
    }

    #[test]
    fn login_entry_quotes_the_path_and_starts_in_the_background() {
        assert_eq!(run_value(r"C:\Program Files\Rig Doctor Globe\rig-doctor-globe.exe"), r#""C:\Program Files\Rig Doctor Globe\rig-doctor-globe.exe" --background"#);
    }

    // cargo test live_os -- --ignored
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn live_os_echo_answers_on_loopback_and_not_from_a_dead_address() {
        let (reply, dead) = win::echo_for_test([127, 0, 0, 1], [240, 0, 0, 1]);
        assert!(reply.is_some_and(|ms| ms < 50.0), "{reply:?}");
        // 240.0.0.0/4 is reserved and never routed, so this echo can't be answered on any network.
        // (The documentation ranges can: some ISPs answer for 192.0.2.1.)
        assert_eq!(dead, None);
    }

    #[cfg(windows)]
    #[test]
    #[ignore]
    fn live_os_reads_focus_and_gpu_without_failing() {
        // Either may be absent (a locked session, no NVIDIA card); neither may crash.
        win::probe_for_test();
    }

    #[test]
    fn games_by_name_folder_or_fullscreen_gpu() {
        // Known by name, even windowed with an idle GPU.
        assert!(is_game("League of Legends.exe", None, false, Some(2)));
        assert!(is_game("cod.exe", None, false, None));
        assert!(is_game("Whatever-Win64-Shipping.exe", None, false, Some(0)));
        // Unknown name, but it runs from a launcher's library.
        assert!(is_game("hades2.exe", Some(r"D:\SteamLibrary\steamapps\common\Hades II\hades2.exe"), false, Some(5)));
        // Unknown and elsewhere: fullscreen with a busy GPU, or fullscreen when the GPU can't be read.
        assert!(is_game("mygame.exe", Some(r"C:\Games\mygame.exe"), true, Some(80)));
        assert!(is_game("mygame.exe", None, true, None));
        assert!(!is_game("mygame.exe", None, true, Some(5)));
        assert!(!is_game("mygame.exe", None, false, Some(99)));
    }

    #[test]
    fn browsers_launchers_and_the_desktop_are_never_games() {
        for exe in ["chrome.exe", "explorer.exe", "msedge.exe", "vlc.exe", "LeagueClientUx.exe", "steam.exe", "rig-doctor-globe.exe"] {
            assert!(!is_game(exe, Some(r"C:\Riot Games\x.exe"), true, Some(99)), "{exe}");
        }
    }

    /// Real program names and folders from an actual gaming PC, each at its worst case for
    /// detection: windowed, with the GPU idle (a menu or loading screen).
    #[test]
    fn installed_games_count_and_their_launchers_do_not() {
        let games = [
            ("League of Legends.exe", r"C:\Riot Games\League of Legends\Game\League of Legends.exe"),
            ("TFTClient.exe", r"C:\Riot Games\Teamfight Tactics\TFTClient.exe"),
            ("cod.exe", r"D:\SteamLibrary\steamapps\common\Call of Duty HQ\cod.exe"),
            ("EscapeFromTarkov.exe", r"D:\Battlestate Games\Escape from Tarkov\EscapeFromTarkov.exe"),
            ("EscapeFromTarkovArena.exe", r"C:\Battlestate Games\Escape from Tarkov Arena\EscapeFromTarkovArena.exe"),
            ("RimWorldWin64.exe", r"C:\Program Files (x86)\Steam\steamapps\common\RimWorld\RimWorldWin64.exe"),
            ("BloonsTD6.exe", r"C:\Program Files (x86)\Steam\steamapps\common\BloonsTD6\BloonsTD6.exe"),
            ("ProjectZomboid64.exe", r"C:\Program Files (x86)\Steam\steamapps\common\ProjectZomboid\ProjectZomboid64.exe"),
            ("ROB RUN.exe", r"D:\SteamLibrary\steamapps\common\Rob Run\ROB RUN.exe"),
            ("FortniteClient-Win64-Shipping.exe", r"C:\Program Files\Epic Games\Fortnite\FortniteGame\Binaries\Win64\FortniteClient-Win64-Shipping.exe"),
            // Call of Duty's second game process, seen in a live session.
            ("sp26-cod.exe", r"D:\SteamLibrary\steamapps\common\Call of Duty HQ\sp26\sp26-cod.exe"),
        ];
        for (exe, path) in games {
            assert!(is_game(exe, Some(path), false, Some(3)), "{exe}");
        }
        // Anti-cheat can hide a game's path. The ones that matter are still known by name.
        for exe in ["League of Legends.exe", "cod.exe", "EscapeFromTarkov.exe", "FortniteClient-Win64-Shipping.exe"] {
            assert!(is_game(exe, None, false, Some(3)), "{exe}");
        }
        let not_games = [
            ("LeagueClientUx.exe", r"C:\Riot Games\League of Legends\LeagueClientUx.exe"),
            ("LeagueClientUxRender.exe", r"C:\Riot Games\League of Legends\LeagueClientUxRender.exe"),
            ("Riot Client.exe", r"C:\Riot Games\Riot Client\Riot Client.exe"),
            ("RiotClientServices.exe", r"C:\Riot Games\Riot Client\RiotClientServices.exe"),
            ("BsgLauncher.exe", r"D:\Battlestate Games\BsgLauncher\BsgLauncher.exe"),
            ("LosslessScaling.exe", r"C:\Program Files (x86)\Steam\steamapps\common\Lossless Scaling\LosslessScaling.exe"),
            ("steam.exe", r"C:\Program Files (x86)\Steam\steam.exe"),
            // Seen running beside a live Call of Duty session and an idle Riot Client.
            ("RiotClientCrashHandler.exe", r"C:\Riot Games\Riot Client\RiotClientCrashHandler.exe"),
            ("bootstrapper.exe", r"D:\SteamLibrary\steamapps\common\Call of Duty HQ\bootstrapper.exe"),
            ("bootstrapperCrashHandler.exe", r"D:\SteamLibrary\steamapps\common\Call of Duty HQ\bootstrappercrashhandler.exe"),
            ("codCrashHandler.exe", r"D:\SteamLibrary\steamapps\common\Call of Duty HQ\codCrashHandler.exe"),
            ("UnityCrashHandler64.exe", r"C:\Program Files (x86)\Steam\steamapps\common\RimWorld\UnityCrashHandler64.exe"),
            ("CODBrokerService.exe", r"D:\SteamLibrary\steamapps\common\Call of Duty HQ\CODBrokerService.exe"),
        ];
        for (exe, path) in not_games {
            assert!(!is_game(exe, Some(path), true, Some(60)), "{exe}");
        }
        assert_eq!(game_name("EscapeFromTarkov.exe", "EscapeFromTarkov"), "Escape from Tarkov");
    }

    #[test]
    fn game_names_prefer_known_then_title_then_process() {
        assert_eq!(game_name("cod.exe", "Call of Duty® HQ"), "Call of Duty");
        assert_eq!(game_name("hades2.exe", " Hades II "), "Hades II");
        assert_eq!(game_name("hades2.exe", ""), "hades2");
        assert_eq!(game_name("x.exe", "A very long window title that would never fit the header").chars().count(), 28);
    }

    #[test]
    fn parses_nvidia_smi_rows() {
        assert_eq!(parse_gpu("66, 82, 9123, 24564, 366.41\r\n"), Some(Gpu { temp_c: 66, util_pct: 82, vram_used_gb: 8.9, vram_total_gb: 24.0, power_w: Some(366.4) }));
        assert_eq!(parse_gpu("66, 82, 9123, 24564, [N/A]").unwrap().power_w, None);
        // Two GPUs: the first. No GPU, an error message, or a missing field: nothing.
        assert_eq!(parse_gpu("50, 1, 1024, 8192\n70, 99, 2048, 8192\n").unwrap().temp_c, 50);
        assert_eq!(parse_gpu(""), None);
        assert_eq!(parse_gpu("NVIDIA-SMI has failed because it couldn't communicate with the NVIDIA driver."), None);
        assert_eq!(parse_gpu("66, [N/A], 9123, 24564"), None);
    }

    #[test]
    fn picks_the_small_extra_display() {
        assert_eq!(pick_monitor(&[(3840, 2160, true), (800, 480, false)]), Some(1));
        // Never the primary, however small; never a normal second monitor.
        assert_eq!(pick_monitor(&[(800, 480, true)]), None);
        assert_eq!(pick_monitor(&[(3840, 2160, true), (1920, 1080, false)]), None);
        // Two candidates: the smaller. Portrait counts too.
        assert_eq!(pick_monitor(&[(1280, 800, false), (2560, 1440, true), (480, 800, false)]), Some(2));
        assert_eq!(pick_monitor(&[]), None);
    }

    #[test]
    fn ingame_numbers_come_from_the_newest_line() {
        let s = |ms: f64, lost: u64| crate::matches::NetSample { t: None, ms, jitter_ms: Some(1.5), lost, sent: 200 };
        let g = ingame_of(&[s(31.0, 0), s(36.04, 3)]).unwrap();
        assert_eq!((g.ms, g.jitter_ms, g.loss_pct), (36.0, Some(1.5), 1.5));
        assert_eq!(g.history, vec![31.0, 36.04]);
        assert_eq!(ingame_of(&[]), None);
    }
}
