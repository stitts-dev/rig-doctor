//! The ways out a player has in this Tarkov raid. The logs name only the Scav exits a PMC was given.
//! The rest are in the list the game itself shows at the start of a raid and on a double press of O.
//! When the player takes a screenshot with the game's own key while it is up, the list is read from
//! that picture by Windows' own text recognition, on this PC. The picture is the player's: it is only
//! read, never changed or deleted. Nothing here takes a picture, looks inside the game or sends it a
//! key.
use crate::tarkov::Exit;
use serde::Serialize;
use std::path::{Path, PathBuf};

/// A way out to show. One the public data doesn't have has no place.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Way {
    pub name: String,
    /// "pmc", "scav", "shared" or "transit".
    pub who: String,
    pub x: Option<f64>,
    pub z: Option<f64>,
    /// The game says it won't let this player out now.
    pub closed: bool,
    /// What it takes to get out here, in a few words, as far as that is known.
    pub needs: Option<String>,
}

/// A line of the game's list.
#[derive(Clone, Debug, PartialEq)]
pub struct Listed {
    name: String,
    closed: bool,
    /// What the list says this player still lacks. It does so only near the exit.
    missing: Option<String>,
}

#[cfg(test)]
impl Listed {
    pub fn for_test(name: &str) -> Listed {
        Listed { name: name.into(), closed: false, missing: None }
    }
}

const UN: &str = "UN not hostile";
const LATER: &str = "Opens later";
const CLIMB: &str = "Ice pick, cord, no armor";

/// What the season's exits ask for, by the game's own names for them. The public data doesn't have
/// it, so this is from players' reports of patch 1.4.0 (26 December 2026). An exit not here has
/// nothing known to say.
const SEASON: &[(&str, &str)] = &[
    ("ex_customs_pmc_trailerpark", "GPS"),
    ("ex_customs_pmc_zb1011", LATER),
    ("ex_customs_pmc_zb1013", "Power on, maybe its key"),
    ("ex_customs_pmc_rail_milbase", "Solo, opens at 25:00"),
    ("ex_customs_pmc_crossroads", UN),
    ("ex_customs_pmc_auto_UN", UN),
    ("ex_interchange_pmc_north_vent", "Solo, no backpack"),
    ("ex_interchange_pmc_railway", "Opens at 25:00"),
    ("ex_interchange_pmc_saferoom", "Close the door"),
    ("ex_interchange_pmc_emercom", UN),
    ("ex_interchange_pmc_auto_UN", UN),
    ("Outskirts", "GPS"),
    ("UN Roadblock", UN),
    ("South V-Ex_UN", UN),
    ("ZB-016", LATER),
    ("RUAF Gate", "Opens later, maybe solo"),
    ("woods_secret_minefield", "1 mine"),
    ("ex_groundzero_pmc_underground_vent", "No backpack, maybe solo"),
    ("Nakatani_stairs_free_exit", "Endurance 5"),
    ("Unity_free_exit", "Opens at 15:00"),
    ("Sandbox_VExit_UN", UN),
    ("Tunnel", "Intellect 7"),
    ("Road_at_railbridge", "Opens at 35:00"),
    ("Pier Boat", LATER),
    ("RedRebel_alp", CLIMB),
    ("Road to Customs", UN),
    ("Shorl_V-Ex_UN", UN),
    ("E2_vent", "No backpack"),
    ("E1", LATER),
    ("E4", LATER),
    ("E7", UN),
    ("E7_car_UN", UN),
    ("Shorl_free_vent", "No backpack"),
    ("Alpinist_light", CLIMB),
    ("Coastal_South_Road", LATER),
    ("EXFIL_Train", LATER),
    ("Nothern_Checkpoint", UN),
    ("V-Ex_light_UN", UN),
];

/// What an exit asks for. A Scav's often has a PMC's name and asks for nothing.
fn needs(e: &Exit, season: bool) -> Option<String> {
    let known = SEASON.iter().find(|(id, _)| season && e.who != "scav" && *id == e.id).map(|(_, n)| n.to_string());
    let flare = e.name.contains("(Flare)").then(|| "Green flare".to_string());
    let fee = e.euros.map(|n| format!("\u{20ac}{n}"));
    let all: Vec<String> = [known, flare, fee].into_iter().flatten().collect();
    (!all.is_empty()).then(|| all.join(", "))
}

/// What a line under an exit says is lacking: "You need GPS in order to extract here (1)".
fn missing(line: &str) -> Option<String> {
    if line.to_lowercase().contains("backpack is too") {
        return Some("Backpack too big".into());
    }
    let (what, rest) = line.trim().strip_prefix("You need ")?.split_once(" in order")?;
    let level = rest.split_once('(').and_then(|(_, n)| n.split_once(')')).map_or("", |(n, _)| n);
    Some(if level.is_empty() || level == "1" { format!("Missing {what}") } else { format!("Missing {what} {level}") })
}

/// A name as text recognition can be compared: letters and digits, with the ones it mixes up made one.
fn plain(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .map(|c| match c {
            'o' | 'ø' => '0',
            'i' | 'l' => '1',
            c => c,
        })
        .collect()
}

/// How many letters differ between two words.
fn apart(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let new = (corner + usize::from(x != *y)).min(row[j] + 1).min(row[j + 1] + 1);
            corner = std::mem::replace(&mut row[j + 1], new);
        }
    }
    row[b.len()]
}

/// The names in the game's list, from the lines of text in a picture: each follows its code, "EXFIL03"
/// or "TRANSIT01", on the same line or the next, and what it asks for is under it. None when the list isn't in the picture.
#[cfg_attr(not(windows), allow(dead_code))]
fn listed(lines: &[String]) -> Option<Vec<Listed>> {
    let mut names: Vec<Listed> = Vec::new();
    let mut code = false;
    let mut distance = false;
    for line in lines {
        let (first, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let word = plain(first);
        let is_code = (word.starts_with("exf") && (6..=8).contains(&word.len())) || (word.starts_with("trans1t") && word.len() > 7);
        let name = if is_code { rest } else { line.trim() };
        // A transit's code is a dim red that is not always read. Its name is enough once an exit was.
        let transit = !names.is_empty() && name.starts_with("Transit to ");
        if (is_code || code || transit) && name.chars().any(char::is_alphabetic) {
            names.push(Listed { name: name.to_string(), closed: false, missing: None });
            code = false;
        } else if let (Some(above), true) = (names.last_mut(), word == "h0st11e") {
            // "Hostile to UN Force", under the exit they guard. Unasked for, it says "Not hostile".
            above.closed = true;
        } else if let (Some(above), Some(what)) = (names.last_mut(), missing(line)) {
            above.missing = Some(what);
        } else {
            // The compass shows a code too, under a distance and with no name after it.
            code = is_code && !distance;
        }
        distance = plain(line).strip_suffix('m').is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    }
    (!names.is_empty()).then_some(names)
}

/// A new reading of the list, on top of the one kept. The list fills in line by line, so one with
/// fewer names was taken too soon: it can close an exit or say what one lacks, but takes none away.
pub fn merge(kept: &[Listed], new: Vec<Listed>) -> Vec<Listed> {
    if new.len() >= kept.len() {
        return new;
    }
    let mut out = kept.to_vec();
    let mut met = vec![false; out.len()];
    for n in new {
        let read = plain(&n.name);
        let off = |l: &Listed| apart(&read, &plain(&l.name));
        // Two exits can have one name, so each is matched once.
        let best = (0..out.len()).filter(|i| !met[*i]).min_by_key(|i| off(&out[*i])).filter(|i| off(&out[*i]) <= misread(&read));
        if let Some(i) = best {
            met[i] = true;
            out[i].closed |= n.closed;
            out[i].missing = n.missing.or(out[i].missing.take());
        }
    }
    out
}

/// How many letters of a name text recognition may have wrong.
fn misread(name: &str) -> usize {
    (name.chars().count() / 4).max(1)
}

/// The ways out of a raid: the listed ones when the list has been read, else every one this side
/// may have. `granted` are the Scav exits the logs say this PMC was given. `season` is whether the
/// season's own rules for exits hold.
pub fn ways(exits: &[Exit], scav: bool, season: bool, granted: &[String], listed: Option<&[Listed]>) -> Vec<Way> {
    let mine = |e: &Exit| e.who == "shared" || if scav { e.who == "scav" } else { e.who != "scav" || granted.contains(&e.id) };
    let way = |e: &Exit| Way { name: e.name.clone(), who: e.who.clone(), x: Some(e.x), z: Some(e.z), closed: false, needs: needs(e, season) };
    let mut out: Vec<Way> = Vec::new();
    let mut add = |w: Way| {
        let near = |a: Option<f64>, b: Option<f64>| a.zip(b).is_none_or(|(a, b)| (a - b).abs() < 30.0);
        if !out.iter().any(|o| o.name == w.name && o.who == w.who && near(o.x, w.x) && near(o.z, w.z)) {
            out.push(w);
        }
    };
    let Some(listed) = listed else {
        exits.iter().filter(|e| mine(e)).for_each(|e| add(way(e)));
        return out;
    };
    for Listed { name, closed, missing } in listed {
        let (read, closed) = (plain(name), *closed);
        let off = |e: &&Exit| apart(&read, &plain(&e.name));
        let best = exits.iter().map(|e| off(&e)).min().filter(|d| *d <= misread(&read));
        let found: Vec<&Exit> = exits.iter().filter(|e| Some(off(e)) == best).collect();
        if found.is_empty() {
            add(Way { name: name.clone(), who: "shared".into(), x: None, z: None, closed, needs: missing.clone() });
        }
        // The list is right even where the data has the exit down for the other side.
        let own = found.iter().any(|e| mine(e));
        found.into_iter().filter(|e| !own || mine(e)).for_each(|e| {
            let w = way(e);
            add(Way { closed, needs: missing.clone().or(w.needs), ..w });
        });
    }
    out
}

/// The Scav exits a line of the game's output log says a PMC has, and when.
fn granted_in(line: &str) -> Option<(String, Vec<String>)> {
    let (_, rest) = line.split_once("[exfiltration] PMC scav exits applied")?;
    let ids = rest.split_once("): [").and_then(|(_, l)| l.split_once(']')).map_or("", |(l, _)| l);
    Some((line.get(..23)?.replace(' ', "T"), ids.split(',').map(str::trim).filter(|i| !i.is_empty()).map(String::from).collect()))
}

/// Follows the output log of the game's newest run. It grows to many megabytes, so only what is new
/// is read.
#[derive(Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Output {
    file: PathBuf,
    read: u64,
    /// When Scav exits were last given out, and which.
    pub granted: Option<(String, Vec<String>)>,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Output {
    pub fn follow(&mut self, run: &Path) {
        use std::io::{Read, Seek, SeekFrom};
        let file = std::fs::read_dir(run).into_iter().flatten().flatten().map(|f| f.path()).filter(|p| p.to_string_lossy().contains(" output_")).max();
        let Some(file) = file else { return };
        if file != self.file {
            (self.file, self.read) = (file, 0);
        }
        let mut new = Vec::new();
        let Ok(mut f) = std::fs::File::open(&self.file) else { return };
        if f.seek(SeekFrom::Start(self.read)).is_err() || f.read_to_end(&mut new).is_err() {
            return;
        }
        // A line still being written is left for the next read.
        new.truncate(new.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1));
        self.read += new.len() as u64;
        if let Some(g) = String::from_utf8_lossy(&new).lines().filter_map(granted_in).last() {
            self.granted = Some(g);
        }
    }
}

/// The text in a picture, line by line.
#[cfg(windows)]
fn text_in(file: &Path) -> windows::core::Result<Vec<String>> {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::{FileAccessMode, StorageFile};
    let stream = StorageFile::GetFileFromPathAsync(&file.as_os_str().into())?.get()?.OpenAsync(FileAccessMode::Read)?.get()?;
    // An HDR screen's pictures have more to a pixel than the reader takes.
    let picture = BitmapDecoder::CreateAsync(&stream)?.get()?.GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)?.get();
    stream.Close()?;
    let lines = OcrEngine::TryCreateFromUserProfileLanguages()?.RecognizeAsync(&picture?)?.get()?.Lines()?;
    lines.into_iter().map(|l| Ok(l.Text()?.to_string())).collect()
}

/// Reads the game's list from one of its own screenshots. None when the list isn't in it.
#[cfg(windows)]
pub fn read(file: &Path) -> Result<Option<Vec<Listed>>, String> {
    use std::os::windows::fs::OpenOptionsExt;
    // Until the game has let go of it, its lower part may be missing.
    let written = || std::fs::OpenOptions::new().read(true).share_mode(0).open(file).is_ok();
    let start = std::time::Instant::now();
    while !written() {
        if start.elapsed() > std::time::Duration::from_secs(3) {
            return Err("The screenshot was not finished.".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    text_in(file).map(|t| listed(&t)).map_err(|e| format!("The screenshot could not be read: {e}"))
}

#[cfg(not(windows))]
pub fn read(_: &Path) -> Result<Option<Vec<Listed>>, String> {
    Err("Only on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exit(id: &str, name: &str, who: &str, x: f64) -> Exit {
        Exit { id: id.into(), name: name.into(), who: who.into(), x, z: 0.0, euros: None }
    }

    /// Interchange, as the public data has it.
    fn mall() -> Vec<Exit> {
        [
            ("s_rail", "Railway Exfil", "scav", 474.6),
            ("safe", "Saferoom Exfil", "pmc", -47.0),
            ("rail", "Railway Exfil", "pmc", 474.8),
            ("s_plant", "Power plant transformer", "scav", -300.0),
            ("un", "UN Checkpoint", "pmc", -321.0),
            ("to_rail", "Exit to Railway", "pmc", 400.0),
            ("camp", "Scav Camp (Co-Op)", "shared", -97.0),
            ("river", "Path to River (Flare)", "pmc", 613.0),
            ("s_em", "Emercom Checkpoint", "scav", -321.0),
            ("old", "Power Station V-Ex", "pmc", -302.0),
            ("pipe", "Roadside Pipeline", "shared", 100.0),
            ("vex", "UN Power Station V-Ex", "pmc", -310.0),
            ("hole", "Hole in the Fence", "pmc", -219.0),
            ("t1", "Transit to Customs", "transit", 280.0),
            ("t2", "Transit to Streets of Tarkov", "transit", 271.0),
        ]
        .map(|(i, n, w, x)| exit(i, n, w, x))
        .into()
    }

    /// What Windows read from a real picture of the list, mistakes and all.
    const READ: &str = "Find an extraction point\nEXFILØI IJN Power Station V-Ex\nNot hostile to UN Force\nEXFILØ2 Roadside Pipeline\nEXFILØ3 Exit to Railway\nEXFILØ4 Saferoom Exfil\nEXFILØ5 IJN Checkpoint\nNot hostile to UN Force\nEXFIL06 Railway Exfil\nEXFILØ7 Path to River (Flare)\nEXFIL08 Railway Exfil\nTRANSITØI\nTransit to Customs\nTRANSITØ2 Transit to Streets of Tarkov";

    fn lines(t: &str) -> Vec<String> {
        t.lines().map(String::from).collect()
    }

    fn names(w: &[Way]) -> Vec<&str> {
        w.iter().map(|w| w.name.as_str()).collect()
    }

    #[test]
    fn the_list_is_read_from_a_real_picture() {
        let list = listed(&lines(READ)).unwrap();
        assert_eq!(list.len(), 10);
        let all = ways(&mall(), false, false, &["s_rail".into()], Some(&list));
        // The PMC's Railway Exfil and the Scav's are two, as in the game's list.
        assert_eq!(names(&all), ["UN Power Station V-Ex", "Roadside Pipeline", "Exit to Railway", "Saferoom Exfil", "UN Checkpoint", "Railway Exfil", "Railway Exfil", "Path to River (Flare)", "Transit to Customs", "Transit to Streets of Tarkov"]);
        assert!(all.iter().all(|w| w.x.is_some()));
    }

    #[test]
    fn a_reading_taken_too_soon_takes_no_exit_away() {
        let all = listed(&lines(READ)).unwrap();
        // 28 December 2026: one name was read of a list of eleven, and the map showed only that one.
        let one = listed(&lines("EXFILØ2 Roadside Pipeline")).unwrap();
        assert_eq!(merge(&all, one.clone()), all);
        assert_eq!(merge(&[], one.clone()), one);
        // What it does say still counts, and a whole one replaces what was kept.
        let said = merge(&all, listed(&lines("EXFILØI IJN Power Station V-Ex\nHostile to UN Force\nEXFILØ4 Saferoom Exfi1\nYou need GPS in order to extract here (1)")).unwrap());
        assert_eq!(said.len(), all.len());
        assert!(said[0].closed && said.iter().filter(|l| l.closed).count() == 1);
        assert_eq!(said[3].missing.as_deref(), Some("Missing GPS"));
        assert_eq!(merge(&said, all.clone()), all);
        // Two with one name are two.
        let rails = merge(&all, listed(&lines("EXFILØ6 Railway Exfil\nHostile to UN Force\nEXFILØ8 Railway Exfil\nHostile to UN Force")).unwrap());
        assert_eq!(rails.iter().filter(|l| l.closed).count(), 2);
        assert_eq!(merge(&all, vec![Listed { name: "Nowhere".into(), closed: true, missing: None }]), all);
    }

    #[test]
    fn codes_and_lost_letters_find_their_exit() {
        let read = "EXFILØ2 ZB-1Ø13\nEXFILØ3 ZB-IØII\nEXFILØ4 Checkpoint\nEXFILØ8 Gate Near Medblock\n313m\nEXFILØ5\n16:15\n00XX0 I pvp";
        let customs = [("ZB-1011", "pmc"), ("ZB-1012", "pmc"), ("ZB-1013", "pmc"), ("Reserve Checkpoint", "scav"), ("UN Checkpoint", "pmc"), ("Gate Near Medblock", "scav")].map(|(n, w)| exit(n, n, w, 0.0));
        assert_eq!(names(&ways(&customs, false, false, &[], listed(&lines(read)).as_deref())), ["ZB-1013", "ZB-1011", "UN Checkpoint", "Gate Near Medblock"]);
    }

    #[test]
    fn an_exit_whose_guards_are_hostile_is_closed() {
        let shut: Vec<String> = ways(&mall(), false, false, &[], listed(&lines(&READ.replace("Not hostile", "Hostile"))).as_deref()).into_iter().filter(|w| w.closed).map(|w| w.name).collect();
        assert_eq!(shut, ["UN Power Station V-Ex", "UN Checkpoint"]);
        assert!(!ways(&mall(), false, false, &[], listed(&lines(READ)).as_deref()).iter().any(|w| w.closed));
    }

    #[test]
    fn what_an_exit_asks_for() {
        let park = exit("ex_customs_pmc_trailerpark", "Trailer Park", "pmc", 0.0);
        let car = Exit { euros: Some(150), ..exit("ex_customs_pmc_auto_UN", "UN Dorms V-Ex", "pmc", 0.0) };
        assert_eq!((needs(&park, true).as_deref(), needs(&park, false)), (Some("GPS"), None), "only the season asks");
        assert_eq!((needs(&car, true).as_deref(), needs(&car, false).as_deref()), (Some("UN not hostile, \u{20ac}150"), Some("\u{20ac}150")));
        assert_eq!(needs(&exit("x", "Railroad Passage (Flare)", "pmc", 0.0), false).as_deref(), Some("Green flare"));
        assert_eq!(needs(&exit("Outskirts", "Outskirts", "scav", 0.0), true), None);
        // Near the exit the game says itself what is lacking.
        let read = lines("EXFILØ5 Trailer Park\nYou need GPS in order to extract here (1)\nEXFILØ6 Tunnel\nYou need Intellect in order to extract here (7)\nEXFILØ7 Sewer River\nYour backpack is too big (0)");
        let said: Vec<_> = listed(&read).unwrap().into_iter().map(|l| l.missing.unwrap()).collect();
        assert_eq!(said, ["Missing GPS", "Missing Intellect 7", "Backpack too big"]);
        assert_eq!(ways(&[park], false, true, &[], listed(&read[..2]).as_deref())[0].needs.as_deref(), Some("Missing GPS"));
    }

    #[test]
    fn a_transit_whose_red_code_was_not_read_is_kept() {
        // 29 December 2026, Shoreline: the code was too dim to read.
        let read = listed(&lines("EXFILØ6 Climber's Trail\nEXFILØ7 Lighthouse\nTransit to Lighthouse")).unwrap();
        assert_eq!(read.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Climber's Trail", "Lighthouse", "Transit to Lighthouse"]);
    }

    #[test]
    fn the_compass_names_no_exit() {
        // 28 and 29 December 2026, Woods: the distance, the code and the time left, all from the compass.
        for clock in ["ÄØ8:5Ø", "{O' 15:02", "Ä 08:38", "Præ"] {
            let read = listed(&lines(&format!("EXFILØ7\nIJN Bridge V-Ex\nEXFILØ8 Boat\n304m\nEXFILØ2\n{clock}"))).unwrap();
            assert_eq!(read.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["IJN Bridge V-Ex", "Boat"]);
        }
        assert_eq!(listed(&lines("Find an extraction point\n669m\nEXFILØ3\nPræ")), None);
    }

    #[test]
    fn a_picture_without_the_list_says_nothing() {
        assert_eq!(listed(&lines("M9A3\nPvP S\nTransit to Customs")), None);
        assert_eq!(listed(&[]), None);
    }

    #[test]
    fn an_exit_the_data_lacks_is_named_without_a_place() {
        let all = ways(&mall(), false, false, &[], Some(&[Listed { name: "Brand New Tunnel".into(), closed: false, missing: None }]));
        assert_eq!(all, [Way { name: "Brand New Tunnel".into(), who: "shared".into(), x: None, z: None, closed: false, needs: None }]);
    }

    #[test]
    fn unread_every_exit_of_the_side_counts_and_the_scav_ones_a_pmc_was_given() {
        let pmc = ways(&mall(), false, false, &["s_plant".into()], None);
        assert!(names(&pmc).contains(&"Power plant transformer") && !names(&pmc).contains(&"Emercom Checkpoint") && names(&pmc).contains(&"Transit to Customs"));
        assert_eq!(names(&ways(&mall(), true, false, &[], None)), ["Railway Exfil", "Power plant transformer", "Scav Camp (Co-Op)", "Emercom Checkpoint", "Roadside Pipeline"]);
    }

    #[test]
    fn scav_exits_given_to_a_pmc_come_from_the_output_log() {
        let line = "2026-12-27 01:36:47.786|1.4.0.0.49581|Info|output|[exfiltration] PMC scav exits applied (000000000000000000000000): [ex_a, ex_b]";
        assert_eq!(granted_in(line), Some(("2026-12-27T01:36:47.786".into(), vec!["ex_a".into(), "ex_b".into()])));
        assert_eq!(granted_in(&line.replace("[ex_a, ex_b]", "mask is 0, no scav exits")).unwrap().1, Vec::<String>::new());
        assert_eq!(granted_in(&line.replace("applied", "granted")), None);

        let dir = std::env::temp_dir().join(format!("rig-output-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("1 output_000.log");
        std::fs::write(&file, &line[..60]).unwrap();
        let mut out = Output::default();
        out.follow(&dir);
        assert_eq!(out.granted, None, "a line still being written");
        std::fs::write(&file, format!("{line}\nmore\n")).unwrap();
        out.follow(&dir);
        assert_eq!(out.granted.as_ref().unwrap().1, ["ex_a", "ex_b"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn letters_apart() {
        assert_eq!((apart("abc", "abc"), apart("abc", "abd"), apart("", "ab"), apart("kitten", "sitting")), (0, 1, 2, 3));
    }

    /// Reads a picture named by RIG_DOCTOR_PICTURE.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn real_picture() {
        let text = text_in(Path::new(&std::env::var("RIG_DOCTOR_PICTURE").unwrap())).unwrap();
        println!("{text:#?}\n{:#?}", listed(&text));
    }
}
