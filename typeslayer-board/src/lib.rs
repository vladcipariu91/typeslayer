//! The leaderboard, as files in the repository.
//!
//! There is no server. A player submits a run by opening an issue whose body
//! carries the replay. A GitHub Action runs this crate's tool on it: the run
//! is replayed with the real game rules and, if it holds up, written into
//! JSON files under `leaderboard/`. The game reads those files back.
//!
//! * `leaderboard/days/<date>.json`: each player's best run of that day.
//! * `leaderboard/alltime.json`: each player's best run ever.
//!
//! The player's name is the GitHub login that opened the issue. GitHub vouches
//! for it, so there is nothing to register and nothing to steal.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use typeslayer_core::balance::TICKS_PER_SECOND;
use typeslayer_core::{Date, Replay, ReplayError, WordBank, ranked_seed, replay};

/// First line of a submission, so the tool can tell a score from any other
/// issue someone opens with a similar title.
pub const SUBMISSION_MARKER: &str = "<!-- typeslayer-score v1 -->";
/// Issue titles start with this. The workflow only runs for such issues.
pub const TITLE_PREFIX: &str = "score:";
/// Largest issue body the tool will read.
pub const MAX_BODY_BYTES: usize = 128 * 1024;

/// One run on a board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// GitHub login, as GitHub spells it.
    pub name: String,
    pub score: u64,
    pub level: u32,
    /// Length of the run.
    pub seconds: u32,
    pub wpm: u32,
    /// Percent, 0 to 100.
    pub accuracy: u32,
    pub kills: u32,
    pub bosses: u32,
    /// The day the run was played, `YYYY-MM-DD`.
    pub date: String,
}

/// The contents of one board file: entries, best first, one per player.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BoardFile {
    #[serde(default)]
    pub entries: Vec<Entry>,
}

impl BoardFile {
    /// Parses a board file. Never panics; rubbish is an error.
    pub fn parse(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|error| error.to_string())
    }

    /// The 1-based rank of each entry: equal scores share a rank.
    pub fn ranks(&self) -> Vec<u32> {
        let mut ranks: Vec<u32> = Vec::with_capacity(self.entries.len());
        for (index, entry) in self.entries.iter().enumerate() {
            let tied = index
                .checked_sub(1)
                .and_then(|previous| self.entries.get(previous).zip(ranks.get(previous)))
                .filter(|(previous, _)| previous.score == entry.score)
                .map(|(_, rank)| *rank);
            ranks.push(tied.unwrap_or(index as u32 + 1));
        }
        ranks
    }

    /// A player's entry and rank, if they are on the board.
    pub fn standing(&self, name: &str) -> Option<(u32, &Entry)> {
        let index = self
            .entries
            .iter()
            .position(|entry| entry.name.eq_ignore_ascii_case(name))?;
        Some((*self.ranks().get(index)?, self.entries.get(index)?))
    }

    /// Adds a run if it is the player's first or beats their earlier one.
    /// Returns whether the board changed.
    pub fn offer(&mut self, entry: &Entry) -> bool {
        let existing = self
            .entries
            .iter()
            .position(|e| e.name.eq_ignore_ascii_case(&entry.name));
        match existing {
            Some(index)
                if self
                    .entries
                    .get(index)
                    .is_some_and(|e| e.score >= entry.score) =>
            {
                return false;
            }
            Some(index) => {
                self.entries.remove(index);
            }
            None => {}
        }
        // After everyone with the same or a better score: first to reach a
        // score keeps the higher place.
        let position = self.entries.partition_point(|e| e.score >= entry.score);
        self.entries.insert(position, entry.clone());
        true
    }
}

/// Where the board files live, relative to a `leaderboard` directory.
pub fn day_file(date: Date) -> PathBuf {
    Path::new("days").join(format!("{date}.json"))
}

pub const ALL_TIME_FILE: &str = "alltime.json";

/// What the game puts in an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submission {
    pub date: Date,
    pub replay: String,
}

impl Submission {
    /// The issue title for a run on `date`.
    pub fn title(date: Date) -> String {
        format!("{TITLE_PREFIX} {date}")
    }

    /// The issue body.
    pub fn body(&self) -> String {
        format!(
            "{SUBMISSION_MARKER}\nA Typeslayer run, submitted by the game. A bot will check it and close this issue.\n\ndate: {}\nreplay: {}\n",
            self.date, self.replay
        )
    }

    /// Reads an issue body. Tolerant of line endings and stray whitespace,
    /// strict about everything else.
    pub fn parse(body: &str) -> Result<Self, Rejection> {
        if body.len() > MAX_BODY_BYTES {
            return Err(Rejection::NotASubmission("the issue body is too large"));
        }
        if !body.contains(SUBMISSION_MARKER) {
            return Err(Rejection::NotASubmission(
                "this issue was not written by the game",
            ));
        }
        let field = |name: &str| {
            body.lines()
                .filter_map(|line| line.trim().strip_prefix(name))
                .map(str::trim)
                .next()
        };
        let date = field("date:")
            .and_then(Date::parse)
            .ok_or(Rejection::NotASubmission(
                "the date is missing or malformed",
            ))?;
        let replay = field("replay:")
            .filter(|replay| !replay.is_empty())
            .ok_or(Rejection::NotASubmission("the replay is missing"))?;
        Ok(Self {
            date,
            replay: replay.to_string(),
        })
    }
}

/// Why a submission was turned down.
#[derive(Debug, Clone, PartialEq)]
pub enum Rejection {
    /// The issue is not a score submission at all, or is mangled.
    NotASubmission(&'static str),
    /// The run is for a day that is over (or has not begun).
    WrongDay { submitted: Date, today: Date },
    /// The replay is of some other seed: another player's run, another day's,
    /// or a local game.
    WrongSeed,
    /// The replay itself does not hold up.
    Replay(ReplayError),
    /// The player name is not something GitHub would produce.
    BadName,
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Rejection::NotASubmission(why) => write!(f, "this is not a valid submission: {why}"),
            Rejection::WrongDay { submitted, today } => write!(
                f,
                "the run is for {submitted}, but today is {today} (UTC); only today's and yesterday's runs are accepted"
            ),
            Rejection::WrongSeed => write!(
                f,
                "the replay is not of your daily run for that day (each player gets their own)"
            ),
            Rejection::Replay(ReplayError::RulesMismatch { .. }) => write!(
                f,
                "this version of the game is out of date; please update and try again"
            ),
            Rejection::Replay(error) => write!(f, "the replay was rejected: {error}"),
            Rejection::BadName => write!(f, "the player name is not valid"),
        }
    }
}

impl std::error::Error for Rejection {}

/// A GitHub login: letters, digits and hyphens, at most 39 characters.
fn is_login(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 39
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Checks a submission and works out what it scored.
///
/// `player` is who opened the issue, as reported by GitHub, never anything
/// taken from the issue text. `today` is the current UTC date.
pub fn evaluate(
    bank: &WordBank,
    player: &str,
    today: Date,
    submission: &Submission,
) -> Result<Entry, Rejection> {
    if !is_login(player) {
        return Err(Rejection::BadName);
    }
    // Yesterday is allowed so a run that crosses midnight still counts.
    if submission.date != today && submission.date != today.previous() {
        return Err(Rejection::WrongDay {
            submitted: submission.date,
            today,
        });
    }
    let decoded = Replay::decode(&submission.replay).map_err(Rejection::Replay)?;
    if decoded.seed != ranked_seed(submission.date, player) {
        return Err(Rejection::WrongSeed);
    }
    let verified = replay::verify(bank, &decoded).map_err(Rejection::Replay)?;
    let stats = verified.stats;
    Ok(Entry {
        name: player.to_string(),
        score: stats.score,
        level: verified.level,
        seconds: decoded.ticks / TICKS_PER_SECOND,
        wpm: stats.wpm().round().clamp(0.0, 9999.0) as u32,
        accuracy: (stats.accuracy() * 100.0).round().clamp(0.0, 100.0) as u32,
        kills: stats.kills,
        bosses: stats.bosses_killed,
        date: submission.date.to_string(),
    })
}

/// What recording a run did to the boards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    pub entry: Entry,
    /// Whether it became the player's best for the day.
    pub improved: bool,
    /// The player's best score for the day after recording.
    pub best: u64,
    /// The player's rank on the day's board after recording.
    pub rank: u32,
    pub players_today: usize,
}

fn read_board(path: &Path) -> io::Result<BoardFile> {
    match fs::read_to_string(path) {
        Ok(text) => BoardFile::parse(&text).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is damaged: {error}", path.display()),
            )
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(BoardFile::default()),
        Err(error) => Err(error),
    }
}

fn write_board(path: &Path, board: &BoardFile) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut text = serde_json::to_string_pretty(board).map_err(io::Error::other)?;
    text.push('\n');
    fs::write(path, text)
}

/// Writes a verified run into the board files under `dir`. Files are touched
/// only if they change, so a run that improves nothing leaves no diff.
pub fn record(dir: &Path, entry: Entry) -> io::Result<Recorded> {
    let date = Date::parse(&entry.date)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "entry has a bad date"))?;
    let day_path = dir.join(day_file(date));
    let mut day = read_board(&day_path)?;
    let improved = day.offer(&entry);
    if improved {
        write_board(&day_path, &day)?;
    }

    let all_time_path = dir.join(ALL_TIME_FILE);
    let mut all_time = read_board(&all_time_path)?;
    if all_time.offer(&entry) {
        write_board(&all_time_path, &all_time)?;
    }

    let (rank, best) = day
        .standing(&entry.name)
        .map_or((0, entry.score), |(rank, best)| (rank, best.score));
    Ok(Recorded {
        entry,
        improved,
        best,
        rank,
        players_today: day.entries.len(),
    })
}

/// The comment the bot leaves on an accepted submission.
pub fn accepted_comment(recorded: &Recorded) -> String {
    let entry = &recorded.entry;
    let headline = if recorded.improved {
        format!(
            "**Recorded.** @{} scored **{}** on {}: rank **#{}** of {} today.",
            entry.name, entry.score, entry.date, recorded.rank, recorded.players_today
        )
    } else {
        format!(
            "**Checked, but not a new best.** This run scored {}; @{}'s best for {} stays **{}** (rank #{}).",
            entry.score, entry.name, entry.date, recorded.best, recorded.rank
        )
    };
    format!(
        "{headline}\n\nLevel {}, {}:{:02}, {} WPM, {}% accuracy, {} kills, {} bosses.",
        entry.level,
        entry.seconds / 60,
        entry.seconds % 60,
        entry.wpm,
        entry.accuracy,
        entry.kills,
        entry.bosses
    )
}

/// The comment the bot leaves on a rejected one.
pub fn rejected_comment(rejection: &Rejection) -> String {
    format!("**Not recorded:** {rejection}.")
}

#[cfg(test)]
mod tests {
    use typeslayer_core::balance::TICK_SECONDS;
    use typeslayer_core::sim::{Bot, BotProfile};
    use typeslayer_core::{Game, Phase};

    use super::*;

    const TODAY: Date = Date {
        year: 2026,
        month: 12,
        day: 1,
    };

    fn bank() -> WordBank {
        WordBank::builtin().expect("built-in word list")
    }

    /// A finished bot run on `player`'s seed for `date`.
    fn run_for(player: &str, date: Date, wpm: f32) -> Submission {
        let mut game = Game::new(bank(), ranked_seed(date, player));
        let mut bot = Bot::new(BotProfile::new(wpm, 0.96), 3);
        while game.phase() == Phase::Playing {
            bot.act(&mut game, TICK_SECONDS);
            game.tick();
        }
        Submission {
            date,
            replay: game.replay().expect("complete record").encode(),
        }
    }

    fn entry(name: &str, score: u64) -> Entry {
        Entry {
            name: name.to_string(),
            score,
            level: 5,
            seconds: 150,
            wpm: 50,
            accuracy: 95,
            kills: 40,
            bosses: 0,
            date: TODAY.to_string(),
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR_FALLBACK")).join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[test]
    fn submissions_round_trip_through_an_issue_body() {
        let submission = run_for("octocat", TODAY, 40.0);
        assert_eq!(Submission::title(TODAY), "score: 2026-12-01");
        let body = submission.body();
        assert!(body.starts_with(SUBMISSION_MARKER));
        assert_eq!(Submission::parse(&body), Ok(submission.clone()));
        // GitHub may hand the body back with Windows line endings.
        assert_eq!(
            Submission::parse(&body.replace('\n', "\r\n")),
            Ok(submission)
        );
    }

    #[test]
    fn other_issues_are_not_submissions() {
        for body in [
            "",
            "My score is 9,999,999 please add me",
            "date: 2026-12-01\nreplay: TSR1:2:1:1:",
            &format!("{SUBMISSION_MARKER}\nreplay: TSR1:2:1:1:"),
            &format!("{SUBMISSION_MARKER}\ndate: tomorrow\nreplay: x"),
            &format!("{SUBMISSION_MARKER}\ndate: 2026-12-01\nreplay:   "),
            &format!("{SUBMISSION_MARKER}\ndate: 2026-12-01"),
        ] {
            assert!(
                matches!(Submission::parse(body), Err(Rejection::NotASubmission(_))),
                "{body:?}"
            );
        }
        let huge = format!("{SUBMISSION_MARKER}\n{}", "x".repeat(MAX_BODY_BYTES));
        assert!(Submission::parse(&huge).is_err());
    }

    #[test]
    fn a_real_run_is_scored_for_the_player_who_opened_the_issue() {
        let submission = run_for("octocat", TODAY, 60.0);
        let entry = evaluate(&bank(), "octocat", TODAY, &submission).expect("accepted");
        assert_eq!(entry.name, "octocat");
        assert_eq!(entry.date, "2026-12-01");
        assert!(entry.score > 1000 && entry.level >= 5, "{entry:?}");
        assert!(entry.seconds > 120 && entry.accuracy > 80);
        // GitHub logins ignore case; so does the seed.
        assert!(evaluate(&bank(), "OctoCat", TODAY, &submission).is_ok());
    }

    #[test]
    fn nobody_can_hand_in_another_players_run() {
        let submission = run_for("octocat", TODAY, 60.0);
        assert_eq!(
            evaluate(&bank(), "mallory", TODAY, &submission),
            Err(Rejection::WrongSeed)
        );
    }

    #[test]
    fn only_today_and_yesterday_are_accepted() {
        let yesterday = TODAY.previous();
        let late = run_for("octocat", yesterday, 30.0);
        assert!(evaluate(&bank(), "octocat", TODAY, &late).is_ok());

        let stale = run_for("octocat", yesterday.previous(), 30.0);
        assert!(matches!(
            evaluate(&bank(), "octocat", TODAY, &stale),
            Err(Rejection::WrongDay { .. })
        ));
        // Relabelling an old run as today's does not help: the seed is the day's.
        let relabelled = Submission {
            date: TODAY,
            ..stale
        };
        assert_eq!(
            evaluate(&bank(), "octocat", TODAY, &relabelled),
            Err(Rejection::WrongSeed)
        );
        let tomorrow = Date::from_days_since_epoch(TODAY.days_since_epoch() + 1);
        let early = run_for("octocat", tomorrow, 30.0);
        assert!(matches!(
            evaluate(&bank(), "octocat", TODAY, &early),
            Err(Rejection::WrongDay { .. })
        ));
    }

    #[test]
    fn tampering_bots_and_odd_names_are_rejected() {
        let honest = run_for("octocat", TODAY, 60.0);
        let mut padded = honest.clone();
        // Claim the run lasted ten seconds longer.
        let mut parts: Vec<String> = padded.replay.split(':').map(str::to_string).collect();
        parts[3] = (parts[3].parse::<u32>().expect("ticks") + 600).to_string();
        padded.replay = parts.join(":");
        assert!(matches!(
            evaluate(&bank(), "octocat", TODAY, &padded),
            Err(Rejection::Replay(ReplayError::Inconsistent))
        ));

        let machine = run_for("octocat", TODAY, 900.0);
        assert!(matches!(
            evaluate(&bank(), "octocat", TODAY, &machine),
            Err(Rejection::Replay(ReplayError::Implausible { .. }))
        ));

        let garbage = Submission {
            date: TODAY,
            replay: "not a replay".into(),
        };
        assert!(matches!(
            evaluate(&bank(), "octocat", TODAY, &garbage),
            Err(Rejection::Replay(ReplayError::Malformed { .. }))
        ));

        for name in [
            "",
            "has space",
            "../../etc/passwd",
            "a/b",
            &"x".repeat(40),
            "émile",
        ] {
            assert_eq!(
                evaluate(&bank(), name, TODAY, &honest),
                Err(Rejection::BadName),
                "{name:?}"
            );
        }
    }

    #[test]
    fn a_board_keeps_each_players_best_in_order_with_shared_ranks() {
        let mut board = BoardFile::default();
        assert!(board.offer(&entry("ana", 500)));
        assert!(board.offer(&entry("bob", 900)));
        assert!(board.offer(&entry("cy", 500)));
        assert!(
            !board.offer(&entry("ANA", 400)),
            "a worse run changes nothing"
        );
        assert!(!board.offer(&entry("ana", 500)), "nor does an equal one");
        let names: Vec<&str> = board.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["bob", "ana", "cy"]);
        assert_eq!(board.ranks(), [1, 2, 2]);
        assert_eq!(
            board.standing("CY").map(|(rank, e)| (rank, e.score)),
            Some((2, 500))
        );
        assert_eq!(board.standing("nobody"), None);

        assert!(board.offer(&entry("cy", 950)));
        let names: Vec<&str> = board.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["cy", "bob", "ana"]);
        assert_eq!(board.entries.len(), 3, "still one entry per player");
    }

    #[test]
    fn board_files_survive_a_round_trip_and_reject_rubbish() {
        let mut board = BoardFile::default();
        board.offer(&entry("ana", 500));
        let text = serde_json::to_string(&board).expect("encode");
        assert_eq!(BoardFile::parse(&text), Ok(board));
        assert_eq!(BoardFile::parse("{}"), Ok(BoardFile::default()));
        for bad in ["", "{\"entries\": 5}", "\u{0}"] {
            assert!(BoardFile::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn recording_writes_the_day_and_all_time_files() {
        let dir = scratch("record");
        let first = record(&dir, entry("ana", 500)).expect("recorded");
        assert_eq!(
            (first.improved, first.best, first.rank, first.players_today),
            (true, 500, 1, 1)
        );
        let second = record(&dir, entry("bob", 900)).expect("recorded");
        assert_eq!((second.rank, second.players_today), (1, 2));

        let day_path = dir.join("days").join("2026-12-01.json");
        let before = fs::read_to_string(&day_path).expect("day file");
        let worse = record(&dir, entry("bob", 100)).expect("recorded");
        assert_eq!((worse.improved, worse.best, worse.rank), (false, 900, 1));
        assert_eq!(fs::read_to_string(&day_path).expect("day file"), before);

        // A lower score on a later day goes on that day's board only.
        let mut later = entry("bob", 300);
        later.date = "2026-12-02".into();
        record(&dir, later).expect("recorded");
        let next_day = read_board(&dir.join("days").join("2026-12-02.json")).expect("board");
        assert_eq!(next_day.entries.len(), 1);
        let all_time = read_board(&dir.join(ALL_TIME_FILE)).expect("board");
        let scores: Vec<(&str, u64)> = all_time
            .entries
            .iter()
            .map(|e| (e.name.as_str(), e.score))
            .collect();
        assert_eq!(scores, [("bob", 900), ("ana", 500)]);
        assert!(
            before.ends_with("\n"),
            "files end with a newline for clean diffs"
        );
    }

    #[test]
    fn a_damaged_board_file_stops_recording_rather_than_being_overwritten() {
        let dir = scratch("damaged");
        fs::create_dir_all(dir.join("days")).expect("dir");
        let path = dir.join("days").join("2026-12-01.json");
        fs::write(&path, "{ this is not json").expect("write");
        let error = record(&dir, entry("ana", 500)).expect_err("must refuse");
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            fs::read_to_string(&path).expect("file"),
            "{ this is not json"
        );
    }

    #[test]
    fn comments_say_what_happened() {
        let dir = scratch("comments");
        let recorded = record(&dir, entry("ana", 500)).expect("recorded");
        let text = accepted_comment(&recorded);
        assert!(text.contains("@ana scored **500**"), "{text}");
        assert!(text.contains("rank **#1** of 1"), "{text}");
        assert!(text.contains("2:30"), "{text}");
        let again = record(&dir, entry("ana", 200)).expect("recorded");
        assert!(accepted_comment(&again).contains("not a new best"));
        assert!(rejected_comment(&Rejection::WrongSeed).starts_with("**Not recorded:**"));
        let old = Rejection::Replay(ReplayError::RulesMismatch {
            expected: 2,
            found: 1,
        });
        assert!(old.to_string().contains("out of date"));
    }
}
