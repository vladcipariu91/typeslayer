//! Runs the real `typeslayer-board` binary the way the workflow does.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use typeslayer_board::{BoardFile, Submission};
use typeslayer_core::balance::TICK_SECONDS;
use typeslayer_core::sim::{Bot, BotProfile};
use typeslayer_core::{Date, Game, Phase, WordBank, ranked_seed};

const TODAY: &str = "2026-12-01";

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("scratch dir");
    dir
}

/// The issue body the game would write for a bot run by `player`.
fn issue_body(player: &str, wpm: f32) -> String {
    let date = Date::parse(TODAY).expect("date");
    let bank = WordBank::builtin().expect("built-in word list");
    let mut game = Game::new(bank, ranked_seed(date, player));
    let mut bot = Bot::new(BotProfile::new(wpm, 0.96), 9);
    while game.phase() == Phase::Playing {
        bot.act(&mut game, TICK_SECONDS);
        game.tick();
    }
    Submission {
        date,
        replay: game.replay().expect("complete record").encode(),
    }
    .body()
}

fn submit(dir: &Path, user: &str, body: &str) -> Output {
    let body_file = dir.join("body.txt");
    fs::write(&body_file, body).expect("write body");
    Command::new(env!("CARGO_BIN_EXE_typeslayer-board"))
        .args(["submit", "--user", user, "--today", TODAY, "--body-file"])
        .arg(&body_file)
        .arg("--dir")
        .arg(dir.join("leaderboard"))
        .output()
        .expect("run typeslayer-board")
}

fn read_board(dir: &Path, file: &str) -> BoardFile {
    let text = fs::read_to_string(dir.join("leaderboard").join(file)).expect("board file");
    BoardFile::parse(&text).expect("valid board")
}

#[test]
fn an_honest_run_is_recorded_and_a_better_one_replaces_it() {
    let dir = scratch("cli-accept");
    let first = submit(&dir, "octocat", &issue_body("octocat", 40.0));
    assert_eq!(first.status.code(), Some(0), "{first:?}");
    let comment = String::from_utf8_lossy(&first.stdout);
    assert!(
        comment.contains("**Recorded.** @octocat scored"),
        "{comment}"
    );
    assert!(comment.contains("rank **#1** of 1 today"), "{comment}");

    let day = read_board(&dir, "days/2026-12-01.json");
    assert_eq!(day.entries.len(), 1);
    let low = day.entries[0].score;
    assert_eq!(read_board(&dir, "alltime.json"), day);

    let second = submit(&dir, "octocat", &issue_body("octocat", 90.0));
    assert_eq!(second.status.code(), Some(0));
    let day = read_board(&dir, "days/2026-12-01.json");
    assert_eq!(day.entries.len(), 1, "still one entry per player");
    assert!(day.entries[0].score > low);

    // A worse run afterwards is checked but changes nothing.
    let before = fs::read(dir.join("leaderboard/days/2026-12-01.json")).expect("file");
    let third = submit(&dir, "octocat", &issue_body("octocat", 40.0));
    assert_eq!(third.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&third.stdout).contains("not a new best"));
    assert_eq!(
        fs::read(dir.join("leaderboard/days/2026-12-01.json")).expect("file"),
        before
    );

    // A second player joins the same board.
    let other = submit(&dir, "hubot", &issue_body("hubot", 60.0));
    assert_eq!(other.status.code(), Some(0));
    assert_eq!(read_board(&dir, "days/2026-12-01.json").entries.len(), 2);
}

#[test]
fn rejections_exit_with_1_and_write_nothing() {
    let dir = scratch("cli-reject");
    let stolen = submit(&dir, "mallory", &issue_body("octocat", 60.0));
    assert_eq!(stolen.status.code(), Some(1));
    let comment = String::from_utf8_lossy(&stolen.stdout);
    assert!(comment.starts_with("**Not recorded:**"), "{comment}");
    assert!(comment.contains("not of your daily run"), "{comment}");

    for body in ["", "please add my score of 9999999", "\u{0}\u{1}\u{2}"] {
        let output = submit(&dir, "octocat", body);
        assert_eq!(output.status.code(), Some(1), "{body:?}");
    }
    // A shell-looking body is just text to the tool.
    let injected = submit(
        &dir,
        "octocat",
        "$(touch pwned); `touch pwned`\nreplay: ; rm -rf /",
    );
    assert_eq!(injected.status.code(), Some(1));
    assert!(!dir.join("pwned").exists());
    assert!(!dir.join("leaderboard").exists(), "nothing was recorded");
}

#[test]
fn tool_failures_exit_with_2() {
    let dir = scratch("cli-errors");
    let missing = Command::new(env!("CARGO_BIN_EXE_typeslayer-board"))
        .args(["submit", "--user", "octocat", "--body-file"])
        .arg(dir.join("nope.txt"))
        .arg("--dir")
        .arg(dir.join("leaderboard"))
        .output()
        .expect("run");
    assert_eq!(missing.status.code(), Some(2));
    for args in [
        vec![],
        vec!["submit"],
        vec!["submit", "--user"],
        vec!["frobnicate"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_typeslayer-board"))
            .args(&args)
            .output()
            .expect("run");
        assert_eq!(output.status.code(), Some(2), "{args:?}");
    }
}
