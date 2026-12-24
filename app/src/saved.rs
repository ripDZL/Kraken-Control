//! Settings of the 2025 boards saved on this PC (Profiles page), in a file of
//! their own: a copy is some 20 KB of JSON, too much for `state.json`, which is
//! rewritten on every small change. Only read when needed, never kept in memory.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::backup::Gen2;
use crate::store::{self, MacroName};

/// Everything on the keyboard pages of a 2025 board, under a name.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    pub keyboard: Gen2,
    /// Names of the macros in it (macro number, name).
    #[serde(default)]
    pub macro_names: Vec<(u8, String)>,
}

impl Saved {
    pub fn is(&self, board: &str, name: &str) -> bool {
        self.keyboard.board == board && self.name == name
    }
}

/// Longest name of a saved copy.
pub const NAME_MAX: usize = 40;

pub fn path() -> PathBuf {
    store::data_dir().join("saved-profiles.json")
}

/// All saved copies; none if there is no file yet. A file that can't be read is
/// an error, so that saving never replaces it with an almost empty one.
pub fn load(path: &Path) -> io::Result<Vec<Saved>> {
    match fs::read(path) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("{} is damaged ({e})", path.display()))),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

pub fn save(path: &Path, list: &[Saved]) -> io::Result<()> {
    store::write_atomic(path, &serde_json::to_vec(list)?)
}

/// Adds a copy, or replaces the one with the same keyboard and name in place.
pub fn put(list: &mut Vec<Saved>, s: Saved) {
    match list.iter_mut().find(|q| q.is(&s.keyboard.board, &s.name)) {
        Some(q) => *q = s,
        None => list.push(s),
    }
}

/// The macro names of one profile on the keyboard, to go with a copy of it.
pub fn macro_names(all: &[MacroName], board: &str, profile: u8) -> Vec<(u8, String)> {
    all.iter().filter(|m| m.board == board && m.profile == profile).map(|m| (m.id, m.name.clone())).collect()
}

/// Gives a profile the macro names of the copy loaded into it.
pub fn set_macro_names(all: &mut Vec<MacroName>, board: &str, profile: u8, names: &[(u8, String)]) {
    all.retain(|m| !(m.board == board && m.profile == profile));
    for (id, name) in names {
        store::set_macro_name(all, board, profile, *id, name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(board: &str, name: &str, tag: u8) -> Saved {
        let keyboard = Gen2 {
            board: board.into(),
            keys: Vec::new(),
            keymap: Vec::new(),
            settings: Default::default(),
            colors: vec![[tag; 3]],
            mt: Vec::new(),
            tgl: Vec::new(),
            dks: Vec::new(),
            macros: Vec::new(),
        };
        Saved { name: name.into(), keyboard, macro_names: vec![(0, "Copy".into())] }
    }

    #[test]
    fn file_round_trip_and_damage() {
        let dir = std::env::temp_dir().join(format!("kraken-saved-{}", std::process::id()));
        let file = dir.join("saved-profiles.json");
        assert!(load(&file).unwrap().is_empty(), "no file yet");
        let mut list = Vec::new();
        put(&mut list, copy("A", "Game", 1));
        put(&mut list, copy("B", "Game", 2)); // same name, other keyboard
        put(&mut list, copy("A", "Game", 3)); // replaces the first in place
        assert_eq!(list.iter().map(|s| s.keyboard.colors[0][0]).collect::<Vec<_>>(), [3, 2]);
        save(&file, &list).unwrap();
        let back = load(&file).unwrap();
        assert_eq!((back.len(), back[0].keyboard.colors[0], back[0].macro_names.clone()), (2, [3; 3], vec![(0, "Copy".to_string())]));
        // A damaged file is reported, not taken for an empty list.
        fs::write(&file, "[{\"name\":").unwrap();
        assert_eq!(load(&file).unwrap_err().kind(), io::ErrorKind::InvalidData);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn macro_names_follow_the_copy() {
        let mut all = Vec::new();
        store::set_macro_name(&mut all, "A", 0, 1, "Old");
        store::set_macro_name(&mut all, "A", 1, 1, "Other profile");
        store::set_macro_name(&mut all, "B", 0, 1, "Other board");
        set_macro_names(&mut all, "A", 0, &[(2, "New".into())]);
        assert_eq!(macro_names(&all, "A", 0), [(2, "New".to_string())]);
        assert_eq!((macro_names(&all, "A", 1).len(), macro_names(&all, "B", 0).len()), (1, 1));
    }
}
