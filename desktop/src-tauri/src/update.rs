//! In-app updates, so an installed copy is never reinstalled by hand.
//!
//! The app asks GitHub for the newest published release (the `latest.json` the release workflow
//! attaches), and installs it with the same installer the user would have run. Three things keep
//! that safe:
//!
//! - Every update is signed in CI and checked against the public key built into this app before
//!   anything runs. A file that isn't ours is refused.
//! - Nothing installs while a game is running: an update restarts the app, and the product rule
//!   is to never get in the way of a match. It waits and tries again.
//! - It installs by itself only when the app is sitting in the background (started with Windows,
//!   main window still minimized). With the window in use, it offers a button instead.
//!
//! A failed check or install changes nothing: the running version carries on and the next pass
//! tries again. Windows release builds only; dev builds and other systems never update.

use serde::Serialize;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};
use tauri_plugin_updater::UpdaterExt;

/// Wait after launch before the first look, so startup isn't competing with it.
const FIRST_CHECK: Duration = Duration::from_secs(20);
/// How often GitHub is asked for a newer release.
const CHECK_EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// How often a found update is reconsidered: a game may have ended since.
const RETRY: Duration = Duration::from_secs(5 * 60);

/// What the app's Update notice shows.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Status {
    /// False for dev builds and systems without in-app updates.
    pub supported: bool,
    /// The running version.
    pub current: String,
    /// The newer version found, if any.
    pub available: Option<String>,
    /// The first line of its release notes.
    pub notes: Option<String>,
    /// The update is downloading or the installer is starting.
    pub installing: bool,
    /// Why it isn't installing right now (a game is running).
    pub held: Option<String>,
    /// Why the last install failed.
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Updates(Mutex<Status>);

/// What to do with an update that has been found.
#[derive(Debug, PartialEq)]
pub enum Action {
    /// Install it now, without asking.
    Install,
    /// Leave it for later and say why.
    Wait(String),
    /// Show the button and let the user choose the moment.
    Offer,
}

/// A game always wins. Otherwise the update goes in by itself only when nobody is using the app:
/// it started with its window closed, and the window is not up now.
pub fn decide(closed_start: bool, window_in_use: bool, game: Option<&str>) -> Action {
    match game {
        Some(game) => Action::Wait(format!("{game} is running. The update installs once it closes.")),
        None if closed_start && !window_in_use => Action::Install,
        None => Action::Offer,
    }
}

/// The first line of release notes that says something, without Markdown heading marks.
pub fn first_line(notes: &str) -> Option<String> {
    notes.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).map(|l| l.chars().take(160).collect())
}

fn supported() -> bool {
    cfg!(windows) && !cfg!(debug_assertions)
}

/// A game that is running or about to start, by name. Blocking: it asks the League client.
pub(crate) fn game_now(dir: &Path) -> Option<String> {
    crate::relay::game_busy(dir).map(|(game, _)| game).or_else(crate::panel::running_game)
}

fn window_in_use(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| w.is_visible().unwrap_or(true) && !w.is_minimized().unwrap_or(false))
}

fn state(app: &AppHandle) -> Arc<Updates> {
    app.state::<Arc<Updates>>().inner().clone()
}

/// Asks GitHub for a newer release and records the answer. A check that fails (offline, nothing
/// published yet) leaves what was known before: it is not something to put in front of the user.
async fn check(app: &AppHandle) {
    let found = match app.updater() {
        Ok(updater) => updater.check().await,
        Err(e) => Err(e),
    };
    let updates = state(app);
    let mut s = updates.0.lock().unwrap();
    match found {
        Ok(Some(update)) => {
            s.notes = update.body.as_deref().and_then(first_line);
            s.available = Some(update.version);
        }
        Ok(None) => (s.available, s.notes) = (None, None),
        Err(e) => eprintln!("update check: {e}"),
    }
}

/// Downloads the update, checks its signature and starts its installer. On Windows the app exits
/// as the installer takes over, and the installer starts the new version with the same arguments.
async fn install(app: &AppHandle) -> Result<(), String> {
    let updates = state(app);
    let update = app.updater().map_err(|e| e.to_string())?.check().await.map_err(|e| e.to_string())?.ok_or("This is already the newest version.")?;
    {
        let mut s = updates.0.lock().unwrap();
        (s.installing, s.error, s.held) = (true, None, None);
    }
    let done = update.download_and_install(|_, _| {}, || {}).await;
    let mut s = updates.0.lock().unwrap();
    s.installing = false;
    done.map_err(|e| {
        let why = format!("The update could not be installed: {e}. Nothing was changed.");
        s.error = Some(why.clone());
        why
    })
}

fn snapshot(app: &AppHandle) -> Status {
    let mut s = state(app).0.lock().unwrap().clone();
    s.supported = supported();
    s.current = app.package_info().version.to_string();
    s
}

#[tauri::command]
pub async fn update_status(app: AppHandle) -> Result<Status, String> {
    let mut s = snapshot(&app);
    if s.available.is_some() && !s.installing {
        let dir = crate::app_dir(&app);
        s.held = crate::relay::blocking(move || Ok(game_now(&dir))).await?.map(|game| format!("{game} is running. The update installs once it closes."));
    }
    Ok(s)
}

/// The Update button. Refuses while a game is running, the same as the automatic path.
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<Status, String> {
    if !supported() {
        return Err("This build doesn't update itself.".into());
    }
    let dir = crate::app_dir(&app);
    if let Some(game) = crate::relay::blocking(move || Ok(game_now(&dir))).await? {
        return Err(format!("{game} is running. Update after the match."));
    }
    install(&app).await?;
    Ok(snapshot(&app))
}

/// Registers the update state and, in a build that can update, keeps looking for one.
/// `closed`: the app started without its window, so nobody is there to press Update.
pub fn start(app: &AppHandle, closed: bool) {
    app.manage(Arc::new(Updates::default()));
    if !supported() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_CHECK);
        let mut checked: Option<Instant> = None;
        loop {
            if checked.is_none_or(|t| t.elapsed() >= CHECK_EVERY) {
                tauri::async_runtime::block_on(check(&app));
                checked = Some(Instant::now());
            }
            let pending = state(&app).0.lock().unwrap().available.is_some();
            if pending && decide(closed, window_in_use(&app), game_now(&crate::app_dir(&app)).as_deref()) == Action::Install {
                // On success the installer has taken over and this process is on its way out.
                if let Err(e) = tauri::async_runtime::block_on(install(&app)) {
                    eprintln!("update: {e}");
                }
            }
            std::thread::sleep(RETRY);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_game_always_holds_the_update() {
        for (background, in_use) in [(true, false), (true, true), (false, true), (false, false)] {
            assert_eq!(decide(background, in_use, Some("League of Legends")), Action::Wait("League of Legends is running. The update installs once it closes.".into()));
        }
    }

    #[test]
    fn installs_unasked_only_when_started_in_the_background_and_left_there() {
        assert_eq!(decide(true, false, None), Action::Install);
        // The user opened the window after a background start, or started the app by hand.
        assert_eq!(decide(true, true, None), Action::Offer);
        assert_eq!(decide(false, true, None), Action::Offer);
        assert_eq!(decide(false, false, None), Action::Offer);
    }

    #[test]
    fn notes_show_their_first_real_line() {
        assert_eq!(first_line("\n\n## Relay\n\n- Turn it on"), Some("Relay".into()));
        assert_eq!(first_line("Faster globe.\nMore."), Some("Faster globe.".into()));
        assert_eq!(first_line(" \n\n"), None);
        assert_eq!(first_line(&"x".repeat(500)).unwrap().len(), 160);
    }
}
