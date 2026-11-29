//! The names this computer is signed in to.
//!
//! Each [`Profile`] pairs a name with the secret key the server issued for
//! it. They live in a small JSON file in the per-user data folder, not in the
//! game folder, so deleting or re-downloading the game does not lose them.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    players: Vec<Profile>,
    /// Name of the player last selected.
    #[serde(default)]
    current: Option<String>,
}

/// The profiles, backed by an optional file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProfileStore {
    path: Option<PathBuf>,
    saved: Saved,
    load_warning: Option<String>,
}

fn same_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

impl ProfileStore {
    /// Profiles that last only as long as the program.
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Opens (or prepares to create) a profile file. Never fails: a missing
    /// file is no profiles, and a damaged one is no profiles plus a warning.
    pub fn open(path: PathBuf) -> Self {
        let (saved, load_warning) = match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<Saved>(&bytes) {
                Ok(saved) => (saved, None),
                Err(_) => (
                    Saved::default(),
                    Some(format!("{} is damaged and was ignored", path.display())),
                ),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Saved::default(), None),
            Err(error) => (
                Saved::default(),
                Some(format!("could not read {}: {error}", path.display())),
            ),
        };
        let mut store = Self {
            path: Some(path),
            saved,
            load_warning,
        };
        store
            .saved
            .players
            .retain(|p| !p.name.is_empty() && !p.key.is_empty());
        if store.current().is_none() {
            store.saved.current = store.saved.players.first().map(|p| p.name.clone());
        }
        store
    }

    pub fn load_warning(&self) -> Option<&str> {
        self.load_warning.as_deref()
    }

    pub fn players(&self) -> &[Profile] {
        &self.saved.players
    }

    /// The player who is playing now, if any name has been set up.
    pub fn current(&self) -> Option<&Profile> {
        let current = self.saved.current.as_deref()?;
        self.saved
            .players
            .iter()
            .find(|p| same_name(&p.name, current))
    }

    /// Adds a name (or replaces its key if already present) and selects it.
    pub fn add(&mut self, profile: Profile) -> Result<(), String> {
        self.saved
            .players
            .retain(|p| !same_name(&p.name, &profile.name));
        self.saved.current = Some(profile.name.clone());
        self.saved.players.push(profile);
        self.save()
    }

    /// Makes `name` the current player. False if it is not on this computer.
    pub fn select(&mut self, name: &str) -> Result<bool, String> {
        let Some(found) = self.saved.players.iter().find(|p| same_name(&p.name, name)) else {
            return Ok(false);
        };
        self.saved.current = Some(found.name.clone());
        self.save().map(|()| true)
    }

    /// Forgets a name on this computer (the server still has it).
    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        self.saved.players.retain(|p| !same_name(&p.name, name));
        if self.current().is_none() {
            self.saved.current = self.saved.players.first().map(|p| p.name.clone());
        }
        self.save()
    }

    fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let text = serde_json::to_string_pretty(&self.saved)
            .map_err(|error| format!("could not encode profiles: {error}"))?;
        write_private(path, &text)
            .map_err(|error| format!("could not save {}: {error}", path.display()))
    }
}

/// Writes atomically, and readable only by the owner where the platform has
/// such a notion: the file holds the keys to the player's names.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    {
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        io::Write::write_all(&mut file, text.as_bytes())?;
    }
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str) -> Profile {
        Profile {
            name: name.to_string(),
            key: format!("key-of-{name}"),
        }
    }

    #[test]
    fn adding_selects_and_names_compare_without_case() {
        let mut store = ProfileStore::in_memory();
        assert_eq!(store.current(), None);
        store.add(profile("Vlad")).expect("in memory");
        store.add(profile("Ana")).expect("in memory");
        assert_eq!(store.current().map(|p| p.name.as_str()), Some("Ana"));
        assert_eq!(store.players().len(), 2);

        assert_eq!(store.select("VLAD"), Ok(true));
        assert_eq!(store.current(), Some(&profile("Vlad")));
        assert_eq!(store.select("nobody"), Ok(false));
        assert_eq!(store.current(), Some(&profile("Vlad")));
    }

    #[test]
    fn adding_a_known_name_replaces_its_key() {
        let mut store = ProfileStore::in_memory();
        store.add(profile("Vlad")).expect("in memory");
        store
            .add(Profile {
                name: "vlad".into(),
                key: "fresh".into(),
            })
            .expect("in memory");
        assert_eq!(store.players().len(), 1);
        assert_eq!(store.current().map(|p| p.key.as_str()), Some("fresh"));
    }

    #[test]
    fn removing_the_current_player_falls_back_to_another() {
        let mut store = ProfileStore::in_memory();
        store.add(profile("Vlad")).expect("in memory");
        store.add(profile("Ana")).expect("in memory");
        store.remove("ana").expect("in memory");
        assert_eq!(store.current().map(|p| p.name.as_str()), Some("Vlad"));
        store.remove("Vlad").expect("in memory");
        assert_eq!(store.current(), None);
        assert!(store.players().is_empty());
    }
}
