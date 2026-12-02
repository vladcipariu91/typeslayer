//! `typeslayer-board`: checks one submitted run and records it.
//!
//! Run by the leaderboard workflow for each `score:` issue:
//!
//!     typeslayer-board submit --user <login> --body-file <path> --dir leaderboard
//!
//! It prints the comment to leave on the issue. Exit status: 0 if the run was
//! checked (whether or not it was a new best), 1 if it was rejected, 2 if the
//! tool itself failed.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use typeslayer_board::{Submission, accepted_comment, evaluate, record, rejected_comment};
use typeslayer_core::{Date, WordBank};

const USAGE: &str = "usage: typeslayer-board submit --user <login> --body-file <path> --dir <leaderboard dir> [--today YYYY-MM-DD]";

struct Options {
    user: String,
    body_file: PathBuf,
    dir: PathBuf,
    today: Option<Date>,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Options, String> {
    if args.next().as_deref() != Some("submit") {
        return Err(USAGE.to_string());
    }
    let (mut user, mut body_file, mut dir, mut today) = (None, None, None, None);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--user" => user = Some(value),
            "--body-file" => body_file = Some(PathBuf::from(value)),
            "--dir" => dir = Some(PathBuf::from(value)),
            "--today" => {
                today = Some(Date::parse(&value).ok_or("--today must look like 2026-12-01")?);
            }
            other => return Err(format!("unknown option {other}\n{USAGE}")),
        }
    }
    Ok(Options {
        user: user.ok_or(USAGE)?,
        body_file: body_file.ok_or(USAGE)?,
        dir: dir.ok_or(USAGE)?,
        today,
    })
}

fn today_utc() -> Date {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    Date::from_days_since_epoch((seconds / 86_400) as i64)
}

fn main() -> ExitCode {
    let options = match parse(std::env::args().skip(1)) {
        Ok(options) => options,
        Err(message) => {
            eprintln!("{message}");
            return ExitCode::from(2);
        }
    };
    let bank = match WordBank::builtin() {
        Ok(bank) => bank,
        Err(error) => {
            eprintln!("built-in word list: {error}");
            return ExitCode::from(2);
        }
    };
    let body = match std::fs::read(&options.body_file) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) => {
            eprintln!("could not read {}: {error}", options.body_file.display());
            return ExitCode::from(2);
        }
    };

    let today = options.today.unwrap_or_else(today_utc);
    let checked = Submission::parse(&body)
        .and_then(|submission| evaluate(&bank, &options.user, today, &submission));
    match checked {
        Err(rejection) => {
            println!("{}", rejected_comment(&rejection));
            ExitCode::from(1)
        }
        Ok(entry) => match record(&options.dir, entry) {
            Ok(recorded) => {
                println!("{}", accepted_comment(&recorded));
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("could not update the board: {error}");
                ExitCode::from(2)
            }
        },
    }
}
