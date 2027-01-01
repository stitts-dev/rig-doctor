//! The names given to the devices at home, kept in one file on this PC. A device is known by its
//! hardware address, which stays here: the page is given a number instead.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const FILE: &str = "home-devices.json";
const NAME_MAX: usize = 40;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Camera,
    Light,
    Other,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Known {
    pub id: u32,
    pub mac: [u8; 6],
    /// Empty until it is given one.
    pub name: String,
    pub kind: Kind,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Store {
    /// The number the next new device gets. 0 is this PC.
    pub next: u32,
    pub devices: Vec<Known>,
    /// The router of the network that was said to be home. Only that network is looked through unasked.
    #[serde(default)]
    pub home: Option<[u8; 6]>,
}

impl Default for Store {
    fn default() -> Self {
        Self { next: 1, devices: Vec::new(), home: None }
    }
}

impl Store {
    pub fn id_of(&mut self, mac: [u8; 6]) -> u32 {
        if let Some(d) = self.devices.iter().find(|d| d.mac == mac) {
            return d.id;
        }
        let id = self.next;
        self.next += 1;
        self.devices.push(Known { id, mac, name: String::new(), kind: Kind::Other });
        id
    }

    /// The name and kind a device was given, if it was.
    pub fn given(&self, id: u32) -> Option<&Known> {
        self.devices.iter().find(|d| d.id == id && !d.name.is_empty())
    }

    pub fn rename(&mut self, id: u32, name: &str, kind: Kind) -> Result<(), String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > NAME_MAX || name.chars().any(char::is_control) {
            return Err(format!("Use a name of 1 to {NAME_MAX} characters."));
        }
        let d = self.devices.iter_mut().find(|d| d.id == id).ok_or("That device isn't on the list any more.")?;
        d.name = name.to_string();
        d.kind = kind;
        Ok(())
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// The saved names. A file that isn't names is set aside, not written over. One that is there but
/// can't be opened just now is an error: going on without it would write over it.
pub fn load(dir: &Path) -> std::io::Result<Store> {
    let bytes = match std::fs::read(file(dir)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Store::default()),
        Err(e) => return Err(e),
    };
    Ok(match serde_json::from_slice::<Store>(&bytes) {
        Ok(mut s) => {
            // Never hand out a number that is in use, whatever the file says.
            s.next = s.devices.iter().map(|d| d.id + 1).max().unwrap_or(1).max(s.next).max(1);
            s
        }
        Err(_) => {
            std::fs::rename(file(dir), dir.join(format!("{FILE}.bad")))?;
            Store::default()
        }
    })
}

/// Keeps the devices that were given a name. The others are not written down.
pub fn save(dir: &Path, store: &Store) -> Result<(), String> {
    let named = Store { next: store.next, home: store.home, devices: store.devices.iter().filter(|d| !d.name.is_empty()).cloned().collect() };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let text = serde_json::to_string_pretty(&named).map_err(|e| e.to_string())?;
    // Written beside it and moved over, so a crash halfway can't lose the names.
    let new = dir.join(format!("{FILE}.new"));
    std::fs::write(&new, text).and_then(|_| std::fs::rename(&new, file(dir))).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: [u8; 6] = [2, 0, 0x5e, 0, 0, 1];
    const B: [u8; 6] = [2, 0, 0x5e, 0, 0, 2];

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rig-doctor-devices-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn named_device_keeps_its_id_after_a_restart() {
        let d = dir("ids");
        let mut s = Store::default();
        let (a, b) = (s.id_of(A), s.id_of(B));
        assert_ne!(a, b);
        s.rename(b, "Porch", Kind::Camera).unwrap();
        save(&d, &s).unwrap();
        let mut back = load(&d).unwrap();
        assert_eq!(back.id_of(B), b);
        assert_eq!(back.given(b).unwrap().name, "Porch");
        assert_eq!(back.given(b).unwrap().kind, Kind::Camera);
        assert_ne!(back.id_of(A), b, "a number in use is never given out again");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn unnamed_devices_are_not_written_down() {
        let d = dir("unnamed");
        let mut s = Store::default();
        s.id_of(A);
        save(&d, &s).unwrap();
        assert!(load(&d).unwrap().devices.is_empty());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn rename_trims_and_checks() {
        let mut s = Store::default();
        let a = s.id_of(A);
        s.rename(a, "  Desk lamp ", Kind::Light).unwrap();
        assert_eq!(s.given(a).unwrap().name, "Desk lamp");
        assert!(s.rename(a, &"x".repeat(40), Kind::Other).is_ok());
        assert!(s.rename(a, &"x".repeat(41), Kind::Other).is_err());
        assert!(s.rename(a, "   ", Kind::Other).is_err());
        assert!(s.rename(a, "a\nb", Kind::Other).is_err());
        assert!(s.rename(99, "Lamp", Kind::Light).is_err());
    }

    #[test]
    fn unreadable_file_is_set_aside() {
        let d = dir("bad");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(FILE), "not json").unwrap();
        assert_eq!(load(&d).unwrap(), Store::default());
        assert_eq!(std::fs::read_to_string(d.join("home-devices.json.bad")).unwrap(), "not json");
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_not_taken_for_an_empty_one() {
        let d = dir("locked");
        // A folder in its place: there, but not readable as a file.
        std::fs::create_dir_all(d.join(FILE)).unwrap();
        assert!(load(&d).is_err());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn kinds_are_saved_in_lower_case() {
        assert_eq!(serde_json::to_string(&Kind::Camera).unwrap(), "\"camera\"");
    }
}
