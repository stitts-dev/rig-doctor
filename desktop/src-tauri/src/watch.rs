//! Brings the app back if it closes without being asked to, for example when Windows runs out of
//! memory. A second, windowless copy of the app waits for the first one to end. An exit code of 0
//! was meant (Quit, closing the window, an update), and the waiting copy ends too. Any other code
//! starts the app again in the background, where it starts its own waiting copy.

/// The flag of the waiting copy: --watch PID LOG.
pub const FLAG: &str = "--watch";

/// Restarts within this many seconds count toward a longer wait.
#[cfg_attr(not(windows), allow(dead_code))]
const RECENT: u64 = 600;
/// Restarts kept in the log.
#[cfg_attr(not(windows), allow(dead_code))]
const KEPT: usize = 50;

/// Seconds to wait before starting the app again. It never gives up, but an app that keeps
/// closing is started at most once every five minutes.
#[cfg_attr(not(windows), allow(dead_code))]
fn pause(log: &str, now: u64) -> u64 {
    let recent = log.lines().filter_map(|l| l.split(' ').next()?.parse::<u64>().ok()).filter(|t| now.saturating_sub(*t) < RECENT).count();
    match recent {
        0 => 3,
        1 => 30,
        _ => 300,
    }
}

/// The log with one more line: when the app closed (Unix seconds) and its exit code.
#[cfg_attr(not(windows), allow(dead_code))]
fn logged(log: &str, now: u64, code: u32) -> String {
    let line = format!("{now} {code:#010x}");
    let mut lines: Vec<&str> = log.lines().chain([line.as_str()]).collect();
    lines.drain(..lines.len().saturating_sub(KEPT));
    lines.join("\n") + "\n"
}

/// Starts the waiting copy for this process. Not in a debug build, which is stopped by hand.
#[cfg(windows)]
pub fn start(app: &tauri::AppHandle) {
    if cfg!(debug_assertions) {
        return;
    }
    let log = crate::app_dir(app).join("restarts.log");
    let started = std::env::current_exe().and_then(|exe| std::process::Command::new(exe).arg(FLAG).arg(std::process::id().to_string()).arg(log).spawn());
    if let Err(e) = started {
        eprintln!("watch: {e}");
    }
}

/// Waits for a process to end and answers with its exit code. None if it can't be watched.
#[cfg(windows)]
fn ended(pid: u32) -> Option<u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, WaitForSingleObject, INFINITE, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE};
    // SAFETY: the handle is checked before use and closed once, and `code` outlives the call.
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut code = 0;
        let known = WaitForSingleObject(process, INFINITE) == WAIT_OBJECT_0 && GetExitCodeProcess(process, &mut code) != 0;
        CloseHandle(process);
        known.then_some(code)
    }
}

/// The waiting copy's whole life.
#[cfg(windows)]
pub fn cli(args: &[String]) -> i32 {
    use std::time::Duration;
    let [pid, log] = args else { return 2 };
    let Some(code) = pid.parse().ok().and_then(ended) else { return 1 };
    if code == 0 {
        return 0;
    }
    let now = crate::geoip::now_secs();
    let before = std::fs::read_to_string(log).unwrap_or_default();
    let _ = std::fs::write(log, logged(&before, now, code));
    std::thread::sleep(Duration::from_secs(pause(&before, now)));
    let Ok(exe) = std::env::current_exe() else { return 1 };
    // Starting it can fail while memory is still short.
    while std::process::Command::new(&exe).arg(crate::panel::BACKGROUND_FLAG).spawn().is_err() {
        std::thread::sleep(Duration::from_secs(10));
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_longer_the_more_often_it_closed_lately() {
        let now = 10_000;
        assert_eq!(pause("", now), 3);
        assert_eq!(pause("9000 0xc0000409\n", now), 3);
        assert_eq!(pause("9900 0xc0000409\n", now), 30);
        assert_eq!(pause("9000 0x00000001\n9500 0x00000001\n9900 0x00000001\n", now), 300);
        assert_eq!(pause("not a line\n", now), 3);
    }

    #[test]
    fn logs_when_and_how_it_closed_and_keeps_the_last_fifty() {
        assert_eq!(logged("", 5, 0xc000_0409), "5 0xc0000409\n");
        let log = (0..60).fold(String::new(), |l, t| logged(&l, t, 1));
        assert_eq!(log.lines().count(), 50);
        assert_eq!(log.lines().last(), Some("59 0x00000001"));
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_exit_code_of_a_process_it_waited_for() {
        let mut child = crate::cmd("cmd").args(["/C", "ping -n 2 127.0.0.1 >nul & exit 7"]).spawn().unwrap();
        assert_eq!(ended(child.id()), Some(7));
        child.wait().unwrap();
    }
}
