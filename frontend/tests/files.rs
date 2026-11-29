//! Tests that touch real files and the real binary. Everything is written
//! under Cargo's per-target temp directory, never the user's home.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use frontend::scores::{MAX_ENTRIES, ScoreEntry, ScoreStore};

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create scratch dir");
    dir
}

fn entry(score: u64) -> ScoreEntry {
    ScoreEntry {
        score,
        wave: 4,
        wpm: 61,
        accuracy: 95,
        won: false,
        seed: 3,
    }
}

fn typeslayer(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_typeslayer"))
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run typeslayer")
}

#[test]
fn scores_survive_a_restart() {
    let path = scratch("scores-restart").join("nested").join("scores.txt");
    let mut store = ScoreStore::open(path.clone());
    assert!(store.board().entries().is_empty());
    assert_eq!(store.load_warning(), None);

    let first = store.record(entry(500));
    assert_eq!((first.rank, first.save_error), (Some(0), None));
    store.record(entry(900));
    assert!(path.exists(), "parent directories are created on demand");
    assert!(
        !path.with_extension("txt.tmp").exists(),
        "no temp file left behind"
    );

    let reopened = ScoreStore::open(path);
    let scores: Vec<u64> = reopened.board().entries().iter().map(|e| e.score).collect();
    assert_eq!(scores, [900, 500]);
}

#[test]
fn a_run_that_misses_the_table_does_not_rewrite_the_file() {
    let path = scratch("scores-full").join("scores.txt");
    let mut store = ScoreStore::open(path.clone());
    for score in 1..=MAX_ENTRIES as u64 {
        store.record(entry(score * 100));
    }
    let before = fs::read_to_string(&path).expect("score file");
    let recorded = store.record(entry(1));
    assert_eq!((recorded.rank, recorded.save_error), (None, None));
    assert_eq!(fs::read_to_string(&path).expect("score file"), before);
}

#[test]
fn a_corrupt_score_file_is_tolerated() {
    let path = scratch("scores-corrupt").join("scores.txt");
    fs::write(
        &path,
        b"\xff\xfe\x00 binary junk\n700 2 40 90 lost 1\nhalf a li",
    )
    .expect("write");
    let mut store = ScoreStore::open(path.clone());
    assert_eq!(store.board().entries().len(), 1);
    assert_eq!(store.board().entries()[0].score, 700);

    store.record(entry(800));
    let text = fs::read_to_string(&path).expect("rewritten file is clean UTF-8");
    assert_eq!(text.lines().filter(|l| !l.starts_with('#')).count(), 2);
}

#[test]
fn an_unwritable_score_location_is_reported_not_fatal() {
    // A regular file where a directory is needed: creating the parent fails.
    let dir = scratch("scores-unwritable");
    let blocker = dir.join("blocker");
    fs::write(&blocker, "x").expect("write");
    let mut store = ScoreStore::open(blocker.join("scores.txt"));
    let recorded = store.record(entry(100));
    assert_eq!(recorded.rank, Some(0), "the run still counts in memory");
    let message = recorded.save_error.expect("a save error");
    assert!(message.contains("could not save"), "{message}");
}

#[test]
fn a_score_path_that_is_a_directory_is_reported_not_fatal() {
    let dir = scratch("scores-is-dir");
    let store = ScoreStore::open(dir.clone());
    assert!(store.board().entries().is_empty());
    assert!(store.load_warning().is_some());
}

#[test]
fn help_and_version_print_and_succeed() {
    let help = typeslayer(&["--help"]);
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("USAGE") && text.contains("--words"), "{text}");

    let version = typeslayer(&["-V"]);
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("typeslayer "));
}

#[test]
fn bad_arguments_exit_with_usage() {
    let output = typeslayer(&["--bogus"]);
    assert_eq!(output.status.code(), Some(2));
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("unknown argument \"--bogus\""), "{text}");
    assert!(text.contains("USAGE"));
}

#[test]
fn a_missing_word_file_is_an_error_message() {
    let missing = scratch("words-missing").join("nope.txt");
    let output = typeslayer(&[
        "--simulate",
        "--runs",
        "1",
        "--words",
        &missing.to_string_lossy(),
    ]);
    assert_eq!(output.status.code(), Some(1));
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("could not read"), "{text}");
    assert!(!text.contains("panicked"), "{text}");
}

#[test]
fn a_bad_word_file_reports_the_line() {
    let dir = scratch("words-bad");
    let cases: [(&str, &[u8], &str); 4] = [
        ("digit.txt", b"[easy]\ncat\nd0g\n", "line 3"),
        ("dup.txt", b"[easy]\ncat\n\n[hard]\ncat\n", "line 5"),
        ("empty.txt", b"", "[easy] tier has no words"),
        ("binary.txt", b"\xff\xfe\x00\x01", "not UTF-8"),
    ];
    for (name, contents, expected) in cases {
        let path = dir.join(name);
        fs::write(&path, contents).expect("write");
        let output = typeslayer(&[
            "--simulate",
            "--runs",
            "1",
            "--words",
            &path.to_string_lossy(),
        ]);
        assert_eq!(output.status.code(), Some(1), "{name}");
        let text = String::from_utf8_lossy(&output.stderr);
        assert!(text.contains(expected), "{name}: {text}");
        assert!(!text.contains("panicked"), "{name}: {text}");
    }
}

#[test]
fn a_custom_word_file_is_used() {
    let path = scratch("words-custom").join("words.txt");
    fs::write(
        &path,
        "# tiny list\n[easy]\nab cd ef gh\n[medium]\nabcde fghij klmno\n[hard]\nabcdefgh ijklmnop\n",
    )
    .expect("write");
    let output = typeslayer(&[
        "--simulate",
        "--runs",
        "2",
        "--wpm",
        "200",
        "--accuracy",
        "100",
        "--words",
        &path.to_string_lossy(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("2 runs"), "{text}");
    assert!(text.contains("won                  100.0%"), "{text}");
}
