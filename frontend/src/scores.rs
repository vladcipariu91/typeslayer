//! The local high-score table.
//!
//! [`ScoreBoard`] is the pure part (parse, insert, serialise). [`ScoreStore`]
//! adds the file. All file access in the whole game lives in this module and
//! in `main.rs`; the core crate never sees a path.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use typeslayer_core::Game;

/// How many entries the table keeps.
pub const MAX_ENTRIES: usize = 10;

const HEADER: &str = "# Typeslayer high scores: score level wpm accuracy% seconds seed";

/// One finished run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoreEntry {
    pub score: u64,
    /// The level the run ended on.
    pub level: u32,
    pub wpm: u32,
    /// Percent, 0 to 100.
    pub accuracy: u32,
    /// How long the run lasted. 0 for entries written before this was kept.
    pub seconds: u32,
    pub seed: u64,
}

impl ScoreEntry {
    /// Summarises a game. Meant for a run that has ended.
    pub fn from_game(game: &Game) -> Self {
        let stats = game.stats();
        Self {
            score: stats.score,
            level: game.level(),
            wpm: stats.wpm().round().clamp(0.0, 9999.0) as u32,
            accuracy: (stats.accuracy() * 100.0).round().clamp(0.0, 100.0) as u32,
            seconds: stats.elapsed.clamp(0.0, 4.0e9) as u32,
            seed: game.seed(),
        }
    }

    fn to_line(self) -> String {
        format!(
            "{} {} {} {} {} {}",
            self.score, self.level, self.wpm, self.accuracy, self.seconds, self.seed
        )
    }

    fn parse_line(line: &str) -> Option<Self> {
        let mut fields = line.split_whitespace();
        let entry = Self {
            score: fields.next()?.parse().ok()?,
            level: fields.next()?.parse().ok()?,
            wpm: fields.next()?.parse().ok()?,
            accuracy: fields.next()?.parse::<u32>().ok().filter(|a| *a <= 100)?,
            seconds: match fields.next()? {
                // Files from before the game became endless recorded
                // "won" or "lost" here. Keep those runs; their length is unknown.
                "won" | "lost" => 0,
                seconds => seconds.parse().ok()?,
            },
            seed: fields.next()?.parse().ok()?,
        };
        fields.next().is_none().then_some(entry)
    }
}

/// The table itself: at most [`MAX_ENTRIES`] entries, best first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScoreBoard {
    entries: Vec<ScoreEntry>,
}

impl ScoreBoard {
    /// Reads a score file's text. Lines that do not parse are skipped: a
    /// damaged file costs the damaged lines, never the game.
    pub fn parse(text: &str) -> Self {
        let mut entries: Vec<ScoreEntry> = text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter_map(ScoreEntry::parse_line)
            .collect();
        entries.sort_by_key(|entry| std::cmp::Reverse(entry.score));
        entries.truncate(MAX_ENTRIES);
        Self { entries }
    }

    pub fn serialize(&self) -> String {
        let mut text = String::from(HEADER);
        text.push('\n');
        for entry in &self.entries {
            text.push_str(&entry.to_line());
            text.push('\n');
        }
        text
    }

    /// Adds a run. Returns its 0-based rank if it made the table.
    pub fn insert(&mut self, entry: ScoreEntry) -> Option<usize> {
        // After every existing entry with an equal or better score: the first
        // to reach a score keeps the higher place.
        let rank = self.entries.partition_point(|e| e.score >= entry.score);
        if rank >= MAX_ENTRIES {
            return None;
        }
        self.entries.insert(rank, entry);
        self.entries.truncate(MAX_ENTRIES);
        Some(rank)
    }

    pub fn entries(&self) -> &[ScoreEntry] {
        &self.entries
    }
}

/// What happened when a run was recorded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// 0-based place in the table, if the run made it.
    pub rank: Option<usize>,
    /// Set when the table changed but could not be written to disk.
    pub save_error: Option<String>,
}

/// A [`ScoreBoard`] backed by an optional file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ScoreStore {
    path: Option<PathBuf>,
    board: ScoreBoard,
    load_warning: Option<String>,
}

impl ScoreStore {
    /// A table that lives only as long as the program.
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Opens (or prepares to create) a score file. Never fails: a missing
    /// file is an empty table, and an unreadable one is an empty table plus a
    /// warning.
    pub fn open(path: PathBuf) -> Self {
        let (board, load_warning) = match fs::read(&path) {
            Ok(bytes) => (ScoreBoard::parse(&String::from_utf8_lossy(&bytes)), None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (ScoreBoard::default(), None),
            Err(error) => (
                ScoreBoard::default(),
                Some(format!("could not read {}: {error}", path.display())),
            ),
        };
        Self {
            path: Some(path),
            board,
            load_warning,
        }
    }

    pub fn board(&self) -> &ScoreBoard {
        &self.board
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn load_warning(&self) -> Option<&str> {
        self.load_warning.as_deref()
    }

    /// Adds a run and, if it made the table, writes the file.
    pub fn record(&mut self, entry: ScoreEntry) -> Recorded {
        let rank = self.board.insert(entry);
        let save_error = match (&self.path, rank) {
            (Some(path), Some(_)) => write_atomically(path, &self.board.serialize())
                .err()
                .map(|error| format!("could not save {}: {error}", path.display())),
            _ => None,
        };
        Recorded { rank, save_error }
    }
}

/// Writes via a sibling temp file and a rename, so a crash mid-write cannot
/// leave a half-written table behind.
fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)?;
    }
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    fs::write(&temp, text)?;
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

/// The per-user folder the game keeps its files in, given a way to read
/// environment variables: `%APPDATA%\\typeslayer` on Windows,
/// `~/Library/Application Support/typeslayer` on macOS, and
/// `$XDG_DATA_HOME/typeslayer` or `~/.local/share/typeslayer` elsewhere.
/// `None` means no location could be worked out.
fn data_dir(env: &impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let var = |name: &str| {
        env(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        var("APPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library").join("Application Support")
    } else {
        match var("XDG_DATA_HOME") {
            Some(dir) => dir,
            None => var("HOME")?.join(".local").join("share"),
        }
    };
    Some(base.join("typeslayer"))
}

fn override_or(
    env: &impl Fn(&str) -> Option<OsString>,
    variable: &str,
    file: &str,
) -> Option<PathBuf> {
    match env(variable).filter(|value| !value.is_empty()) {
        Some(explicit) => Some(PathBuf::from(explicit)),
        None => Some(data_dir(env)?.join(file)),
    }
}

/// The high-score file: `TYPESLAYER_SCORES` if set, otherwise `scores.txt` in
/// the game's data folder. `None` means scores stay in memory.
pub fn default_path(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    override_or(&env, "TYPESLAYER_SCORES", "scores.txt")
}

/// The file holding the player's leaderboard names: `TYPESLAYER_PROFILES` if
/// set, otherwise `profiles.json` in the game's data folder.
pub fn profiles_path(env: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    override_or(&env, "TYPESLAYER_PROFILES", "profiles.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(score: u64) -> ScoreEntry {
        ScoreEntry {
            score,
            level: 3,
            wpm: 55,
            accuracy: 97,
            seconds: 95,
            seed: 9,
        }
    }

    #[test]
    fn round_trips_through_text() {
        let mut board = ScoreBoard::default();
        board.insert(entry(100));
        board.insert(ScoreEntry {
            seconds: u32::MAX,
            level: 10,
            seed: u64::MAX,
            ..entry(u64::MAX)
        });
        let text = board.serialize();
        assert!(text.starts_with('#'));
        assert_eq!(ScoreBoard::parse(&text), board);
    }

    #[test]
    fn keeps_the_best_ten_in_order() {
        let mut board = ScoreBoard::default();
        for score in [50, 10, 90, 30, 70, 20, 80, 40, 60, 100] {
            assert!(board.insert(entry(score)).is_some());
        }
        assert_eq!(board.insert(entry(5)), None, "too low for a full table");
        assert_eq!(board.insert(entry(95)), Some(1));
        let scores: Vec<u64> = board.entries().iter().map(|e| e.score).collect();
        assert_eq!(scores, [100, 95, 90, 80, 70, 60, 50, 40, 30, 20]);
    }

    #[test]
    fn ties_rank_below_the_earlier_run() {
        let mut board = ScoreBoard::default();
        board.insert(ScoreEntry {
            seed: 1,
            ..entry(50)
        });
        assert_eq!(
            board.insert(ScoreEntry {
                seed: 2,
                ..entry(50)
            }),
            Some(1)
        );
        assert_eq!(board.entries()[0].seed, 1);
    }

    #[test]
    fn damaged_files_lose_only_the_damaged_lines() {
        let text = "\u{0}\u{1}garbage\n\
                    100 3 55 97 88 9\n\
                    not a number 3 55 97 lost 9\n\
                    200 3 55 97 maybe 9\n\
                    250 3 55 97 -4 9\n\
                    300 3 55 250 won 9\n\
                    400 3 55 97 won 9 extra\n\
                    -5 3 55 97 won 9\n\
                    500 3 55\n\
                    \n\
                    600 10 80 99 won 12\n";
        let board = ScoreBoard::parse(text);
        let scores: Vec<u64> = board.entries().iter().map(|e| e.score).collect();
        assert_eq!(scores, [600, 100]);
        // The 600 line is in the old format: kept, with an unknown length.
        assert_eq!(board.entries()[0].seconds, 0);
        assert_eq!(board.entries()[1].seconds, 88);
        assert_eq!(ScoreBoard::parse(""), ScoreBoard::default());
    }

    #[test]
    fn oversized_files_are_trimmed_and_sorted() {
        let text: String = (1..=50).map(|n| format!("{n} 1 1 1 lost 1\n")).collect();
        let board = ScoreBoard::parse(&text);
        assert_eq!(board.entries().len(), MAX_ENTRIES);
        assert_eq!(board.entries()[0].score, 50);
    }

    #[test]
    fn in_memory_store_records_without_a_file() {
        let mut store = ScoreStore::in_memory();
        let recorded = store.record(entry(10));
        assert_eq!(
            recorded,
            Recorded {
                rank: Some(0),
                save_error: None
            }
        );
        assert_eq!(store.path(), None);
        assert_eq!(store.board().entries().len(), 1);
    }

    #[test]
    fn default_path_follows_the_environment() {
        let env = |pairs: &'static [(&'static str, &'static str)]| {
            move |name: &str| {
                pairs
                    .iter()
                    .find(|(key, _)| *key == name)
                    .map(|(_, value)| OsString::from(value))
            }
        };
        assert_eq!(
            default_path(env(&[
                ("TYPESLAYER_SCORES", "/x/s.txt"),
                ("HOME", "/home/a")
            ])),
            Some(PathBuf::from("/x/s.txt"))
        );
        assert_eq!(default_path(env(&[])), None);
        assert_eq!(default_path(env(&[("HOME", ""), ("APPDATA", "")])), None);
        let home =
            default_path(env(&[("HOME", "/home/a"), ("APPDATA", "/appdata")])).expect("a location");
        assert!(home.ends_with("typeslayer/scores.txt"), "{home:?}");

        let profiles = profiles_path(env(&[("HOME", "/home/a"), ("APPDATA", "/appdata")]))
            .expect("a location");
        assert_eq!(profiles.parent(), home.parent(), "both live in one folder");
        assert!(profiles.ends_with("typeslayer/profiles.json"));
        assert_eq!(
            profiles_path(env(&[("TYPESLAYER_PROFILES", "/x/p.json")])),
            Some(PathBuf::from("/x/p.json"))
        );
        assert_eq!(profiles_path(env(&[])), None);
    }
}
