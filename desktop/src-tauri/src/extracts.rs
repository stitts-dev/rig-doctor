//! The ways out a player has in this Tarkov raid. The logs name only the Scav exits a PMC was given.
//! The rest are in the list the game itself shows at the start of a raid and on a double press of O,
//! so that is read from a screenshot the NVIDIA app takes, by Windows' own text recognition, on this
//! PC. The screenshot is deleted once read. Nothing here looks inside the game or sends it a key.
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
/// or "TRANSIT01", on the same line or the next. None when the list isn't in the picture.
#[cfg_attr(not(windows), allow(dead_code))]
fn listed(lines: &[String]) -> Option<Vec<String>> {
    let mut names = Vec::new();
    let mut code = false;
    for line in lines {
        let (first, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
        let word = plain(first);
        let is_code = (word.starts_with("exf") && (6..=8).contains(&word.len())) || (word.starts_with("trans1t") && word.len() > 7);
        let name = if is_code { rest } else { line.trim() };
        if (is_code || code) && name.chars().any(char::is_alphabetic) {
            names.push(name.to_string());
            code = false;
        } else {
            code |= is_code;
        }
    }
    (!names.is_empty()).then_some(names)
}

/// The ways out of a raid: the listed ones when the list has been read, else every one this side
/// may have. `granted` are the Scav exits the logs say this PMC was given.
pub fn ways(exits: &[Exit], scav: bool, granted: &[String], listed: Option<&[String]>) -> Vec<Way> {
    let mine = |e: &Exit| e.who == "shared" || if scav { e.who == "scav" } else { e.who != "scav" || granted.contains(&e.id) };
    let way = |e: &Exit| Way { name: e.name.clone(), who: e.who.clone(), x: Some(e.x), z: Some(e.z) };
    let mut out: Vec<Way> = Vec::new();
    let mut add = |w: Way| {
        // One gate is often listed once for each side.
        let near = |a: Option<f64>, b: Option<f64>| a.zip(b).is_none_or(|(a, b)| (a - b).abs() < 30.0);
        if !out.iter().any(|o| o.name == w.name && near(o.x, w.x) && near(o.z, w.z)) {
            out.push(w);
        }
    };
    let Some(listed) = listed else {
        exits.iter().filter(|e| mine(e)).for_each(|e| add(way(e)));
        return out;
    };
    for name in listed {
        let read = plain(name);
        let off = |e: &&Exit| apart(&read, &plain(&e.name));
        let best = exits.iter().map(|e| off(&e)).min().filter(|d| *d <= (read.chars().count() / 4).max(1));
        let found: Vec<&Exit> = exits.iter().filter(|e| Some(off(e)) == best).collect();
        if found.is_empty() {
            add(Way { name: name.clone(), who: "shared".into(), x: None, z: None });
        }
        // The list is right even where the data has the exit down for the other side.
        let own = found.iter().any(|e| mine(e));
        found.into_iter().filter(|e| !own || mine(e)).for_each(|e| add(way(e)));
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

/// Takes a screenshot and reads the game's list from it. None when the list wasn't up.
#[cfg(windows)]
pub fn look() -> Result<Option<Vec<String>>, String> {
    let file = crate::desk::screenshot()?;
    // The file is there before all of it has been written.
    let mut text = text_in(&file);
    for _ in 0..10 {
        if text.is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        text = text_in(&file);
    }
    if let Err(e) = std::fs::remove_file(&file) {
        eprintln!("extracts: {}: {e}", file.display());
    }
    text.map(|t| listed(&t)).map_err(|e| format!("The screenshot could not be read: {e}"))
}

#[cfg(not(windows))]
pub fn look() -> Result<Option<Vec<String>>, String> {
    Err("Only on Windows.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exit(id: &str, name: &str, who: &str, x: f64) -> Exit {
        Exit { id: id.into(), name: name.into(), who: who.into(), x, z: 0.0 }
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
        let all = ways(&mall(), false, &["s_rail".into()], Some(&list));
        // The two Railway Exfils are one gate.
        assert_eq!(names(&all), ["UN Power Station V-Ex", "Roadside Pipeline", "Exit to Railway", "Saferoom Exfil", "UN Checkpoint", "Railway Exfil", "Path to River (Flare)", "Transit to Customs", "Transit to Streets of Tarkov"]);
        assert!(all.iter().all(|w| w.x.is_some()));
    }

    #[test]
    fn a_picture_without_the_list_says_nothing() {
        assert_eq!(listed(&lines("M9A3\nPvP S\nTransit to Customs")), None);
        assert_eq!(listed(&[]), None);
    }

    #[test]
    fn an_exit_the_data_lacks_is_named_without_a_place() {
        let all = ways(&mall(), false, &[], Some(&["Brand New Tunnel".into()]));
        assert_eq!(all, [Way { name: "Brand New Tunnel".into(), who: "shared".into(), x: None, z: None }]);
    }

    #[test]
    fn unread_every_exit_of_the_side_counts_and_the_scav_ones_a_pmc_was_given() {
        let pmc = ways(&mall(), false, &["s_plant".into()], None);
        assert!(names(&pmc).contains(&"Power plant transformer") && !names(&pmc).contains(&"Emercom Checkpoint") && names(&pmc).contains(&"Transit to Customs"));
        assert_eq!(names(&ways(&mall(), true, &[], None)), ["Railway Exfil", "Power plant transformer", "Scav Camp (Co-Op)", "Emercom Checkpoint", "Roadside Pipeline"]);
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

    /// Takes a real screenshot, reads it and deletes it.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn real_look() {
        println!("{:?}", look());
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
