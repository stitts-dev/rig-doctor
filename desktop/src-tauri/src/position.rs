//! Where the player has been in this Tarkov raid. The game writes the place and the way the player
//! faces into the name of each screenshot its own key takes, so the names in its screenshot folder
//! are all this reads, and never the game. Without a screenshot there is no place. What the pictures
//! themselves are read for is in extracts.rs.
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Where the player was when a screenshot was taken, in the game's metres.
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
pub struct Here {
    pub x: f64,
    /// How high up.
    pub y: f64,
    pub z: f64,
    /// Which way they faced: degrees from the z axis towards the x axis.
    pub turn: f64,
}

/// The game's screenshot folder.
pub fn folder() -> Option<PathBuf> {
    Some(dirs::document_dir()?.join("Escape from Tarkov").join("Screenshots"))
}

/// When a file was last put in the folder, or taken out.
pub fn changed(folder: &Path) -> Option<SystemTime> {
    std::fs::metadata(folder).ok()?.modified().ok()
}

/// Waits until the folder has changed since `seen`, but no longer than `most`.
pub fn wait(folder: &Path, seen: Option<SystemTime>, most: Duration) {
    let start = Instant::now();
    while start.elapsed() < most && changed(folder) == seen {
        std::thread::sleep(LOOK_EVERY);
    }
}

/// How often the folder is looked at while a raid is on. It is one question about one folder.
const LOOK_EVERY: Duration = Duration::from_millis(100);

/// The screenshots taken in the raid that began then, oldest first, each with where the player was.
pub fn shots(folder: &Path, since: &str) -> Vec<(PathBuf, Here)> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let shots = files.filter_map(|f| {
        let taken = f.metadata().ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some((f.file_name().into_string().ok()?, taken.as_secs() as i64))
    });
    since_then(shots.collect(), since).into_iter().map(|(name, here)| (folder.join(name), here)).collect()
}

/// The same from file names and when each file was written. `since` is in this PC's own time.
fn since_then(shots: Vec<(String, i64)>, since: &str) -> Vec<(String, Here)> {
    let Some(since) = seconds(since) else { return Vec::new() };
    let mut all: Vec<(i64, (String, Here))> = shots
        .into_iter()
        .filter_map(|(name, written)| {
            let (at, here) = named(&name)?;
            // The name has this PC's own time, but only to about a minute. The file has the second,
            // in UTC. Between them they give the time zone, and so the second in this PC's time.
            let zone = ((seconds(at.as_str())? - written) as f64 / QUARTER).round() * QUARTER;
            Some((written + zone as i64, (name, here)))
        })
        .filter(|(at, _)| *at >= since)
        .collect();
    all.sort_by_key(|(at, _)| *at);
    all.into_iter().map(|(_, shot)| shot).collect()
}

/// Time zones are whole quarters of an hour apart.
const QUARTER: f64 = 900.0;

/// The time and place in a screenshot's name, "2026-10-02[10-41]_x, y, z_a rotation_... (0).png".
fn named(name: &str) -> Option<(String, Here)> {
    let (at, rest) = name.split_once("]_")?;
    let (day, minute) = at.split_once('[')?;
    let mut parts = rest.split('_').map(|p| p.split(", ").map(|n| n.parse::<f64>().ok().filter(|n| n.is_finite())).collect::<Option<Vec<f64>>>());
    let [x, y, z] = parts.next()??[..] else { return None };
    let [a, b, c, d] = parts.next()??[..] else { return None };
    // Where that rotation points a camera that looked along z.
    let (ahead_x, ahead_z) = (2.0 * (a * c + d * b), 1.0 - 2.0 * (a * a + b * b));
    Some((format!("{day} {}", minute.replace('-', ":")), Here { x, y, z, turn: ahead_x.atan2(ahead_z).to_degrees() }))
}

/// Seconds from 1970 to "2026-10-02 10:41", or the logs' "2026-10-02T10:41:30.000", as if that were UTC.
fn seconds(at: &str) -> Option<i64> {
    let (day, time) = at.split_once([' ', 'T'])?;
    let numbers = |text: &str, by: char| text.split('.').next()?.split(by).map(|n| n.parse::<i32>().ok().map(i64::from)).collect::<Option<Vec<i64>>>();
    let [y, m, d] = numbers(day, '-')?[..] else { return None };
    let time = numbers(time, ':')?;
    let (h, min, s) = (*time.first()?, *time.get(1)?, time.get(2).copied().unwrap_or(0));
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some(days * 86_400 + h * 3600 + min * 60 + s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "2026-10-02[10-41]_-362.63, -32.91, 35.88_-0.00370, 0.98522, 0.02967, 0.16867_9.90 (0).png";

    #[test]
    fn a_screenshot_name_says_where() {
        let (at, here) = named(NAME).unwrap();
        assert_eq!(at, "2026-10-02 10:41");
        assert_eq!((here.x, here.y, here.z), (-362.63, -32.91, 35.88));
        assert!((here.turn - 160.6).abs() < 0.1, "{}", here.turn);
        // One from 2024, with fewer decimals.
        let (_, here) = named("2024-11-09[12-22]_-113.0, 4.6, -356.2_0.2, -0.4, 0.1, 0.9_4.57 (0).png").unwrap();
        assert_eq!((here.x, here.y, here.z), (-113.0, 4.6, -356.2));
        // Quarter turns: ahead along z, then along x.
        assert_eq!(named("2026-10-02[10-41]_1, 2, 3_0, 0, 0, 1_9.90 (0).png").unwrap().1.turn, 0.0);
        assert!((named("2026-10-02[10-41]_1, 2, 3_0, 0.70711, 0, 0.70711_9.90 (0).png").unwrap().1.turn - 90.0).abs() < 0.01);
    }

    #[test]
    fn other_files_say_nothing() {
        for name in ["", "notes.txt", "2026-10-02[10-41] (0).png", "2026-10-02[10-41]_1, 2_0, 0, 0, 1_9.90 (0).png", "2026-10-02[10-41]_1, 2, x_0, 0, 0, 1_9.90 (0).png", "2026-10-02[10-41]_NaN, 2, 3_0, 0, 0, 1_9.90 (0).png", "9223372036854775807-01-01[00-00]_1, 2 (0).png", "é]_1, 2, 3_0, 0, 0, 1_9 (0).png"] {
            assert_eq!(named(name), None, "{name}");
        }
    }

    #[test]
    fn a_new_screenshot_ends_the_wait() {
        let dir = std::env::temp_dir().join(format!("rd-wait-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let seen = changed(&dir);
        let start = Instant::now();
        wait(&dir, seen, Duration::from_millis(300));
        assert!(start.elapsed() >= Duration::from_millis(300), "nothing new");
        let (start, file) = (Instant::now(), dir.join(NAME));
        let taken = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(200));
            std::fs::write(file, "").unwrap();
        });
        wait(&dir, seen, Duration::from_secs(20));
        let took = start.elapsed();
        taken.join().unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(took >= Duration::from_millis(150) && took < Duration::from_secs(10), "{took:?}");
    }

    /// 2026-10-02 10:41:30 in a zone four hours behind UTC.
    const TAKEN: i64 = 1_790_952_090;

    #[test]
    fn only_this_raids_screenshots_count() {
        let shot = |minute: u32, x: i32, after: i64| (format!("2026-10-02[10-{minute}]_{x}, 2, 3_0, 0, 0, 1_9.90 (0).png"), TAKEN + after);
        let shots = vec![
            // Out of order, as a folder may list them, and two from the same spot.
            shot(44, 3, 180),
            shot(41, 1, 0),
            shot(42, 2, 60),
            shot(43, 2, 120),
            // The name's minute is sometimes the next one.
            shot(41, 9, -40),
            ("desktop.ini".into(), TAKEN),
        ];
        let xs = |since: &str| since_then(shots.clone(), &since.replace(' ', "T")).iter().map(|(_, h)| h.x).collect::<Vec<_>>();
        assert_eq!(xs("2026-10-02 10:41:00.000"), [1.0, 2.0, 2.0, 3.0], "the one at 10:40:50 was before it");
        assert_eq!(xs("2026-10-02 10:42:00.000"), [2.0, 2.0, 3.0]);
        assert_eq!(xs("2026-10-02 11:00:00.000"), [0.0; 0]);
        assert_eq!(xs("2026-10-01 10:41:00.000").len(), 5, "a raid from the day before");
        assert_eq!(xs("nonsense"), [0.0; 0]);
        let odd = vec![("9223372036854775807-01-01[00-00]_1, 2, 3_0, 0, 0, 1_9 (0).png".to_string(), TAKEN)];
        assert_eq!(since_then(odd, "2026-10-02T10:41:00.000"), [], "no such year");
    }
}
