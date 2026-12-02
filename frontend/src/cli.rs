//! Command-line parsing. Hand-rolled: three flags do not justify a crate.

use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

pub const USAGE: &str = "\
Typeslayer - a terminal typing roguelike

USAGE:
    typeslayer [OPTIONS]

OPTIONS:
    --seed <N>        Play a specific run (same seed, same enemies and words)
    --words <FILE>    Use a custom word list instead of the built-in one
    --scores <FILE>   Where to keep high scores (default: per-user data dir)
    --no-scores       Do not read or write a high-score file
    --offline         Do not contact the leaderboard (GitHub)
    --simulate        Play bot runs headlessly and print balance figures
        --wpm <N>         Bot typing speed for --simulate (default 60)
        --accuracy <P>    Bot accuracy in percent for --simulate (default 95)
        --runs <N>        Number of seeds for --simulate (default 200)
    -h, --help        Show this help
    -V, --version     Show the version

IN GAME:
    a-z         type            Backspace   delete a letter
    Ctrl+U      clear input     Tab / Esc   pause
    Esc         quit (from the title, pause and end screens)
    Ctrl+C      quit immediately";

/// Options for a normal interactive game.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PlayOptions {
    pub seed: Option<u64>,
    pub words: Option<PathBuf>,
    pub scores: ScoresOption,
    /// Never contact the leaderboard.
    pub offline: bool,
}

/// Where high scores live.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ScoresOption {
    /// The per-user default location.
    #[default]
    Default,
    /// A file chosen with `--scores`.
    File(PathBuf),
    /// `--no-scores`: keep them in memory only.
    Disabled,
}

/// Options for `--simulate`.
#[derive(Debug, Clone, PartialEq)]
pub struct SimOptions {
    pub seed: u64,
    pub words: Option<PathBuf>,
    pub wpm: f32,
    /// Percent, 0 to 100.
    pub accuracy: f32,
    pub runs: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    Play(PlayOptions),
    Simulate(SimOptions),
    Help,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliError {
    UnknownArgument(String),
    MissingValue(&'static str),
    InvalidValue {
        flag: &'static str,
        value: String,
        expected: &'static str,
    },
    NotUnicode,
    SimulateOnly(&'static str),
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CliError::UnknownArgument(arg) => write!(f, "unknown argument \"{arg}\""),
            CliError::MissingValue(flag) => write!(f, "{flag} needs a value"),
            CliError::InvalidValue {
                flag,
                value,
                expected,
            } => write!(f, "{flag}: \"{value}\" is not {expected}"),
            CliError::NotUnicode => write!(f, "an argument is not valid Unicode"),
            CliError::SimulateOnly(flag) => write!(f, "{flag} only applies with --simulate"),
        }
    }
}

impl std::error::Error for CliError {}

/// Parses the arguments after the program name.
pub fn parse<I>(args: I) -> Result<Command, CliError>
where
    I: IntoIterator<Item = OsString>,
{
    let mut play = PlayOptions::default();
    let mut simulate = false;
    let mut wpm: Option<f32> = None;
    let mut accuracy: Option<f32> = None;
    let mut runs: Option<u32> = None;

    let mut args = args.into_iter();
    while let Some(raw) = args.next() {
        let Some(arg) = raw.to_str() else {
            return Err(CliError::NotUnicode);
        };
        // Accept both `--flag value` and `--flag=value`.
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value.to_string())),
            _ => (arg, None),
        };
        let mut value = |flag: &'static str| -> Result<OsString, CliError> {
            match inline.clone() {
                Some(value) => Ok(OsString::from(value)),
                None => args.next().ok_or(CliError::MissingValue(flag)),
            }
        };

        match name {
            "-h" | "--help" => return Ok(Command::Help),
            "-V" | "--version" => return Ok(Command::Version),
            "--simulate" => simulate = true,
            "--no-scores" => play.scores = ScoresOption::Disabled,
            "--offline" => play.offline = true,
            "--seed" => play.seed = Some(number(value("--seed")?, "--seed", "a whole number")?),
            "--words" => play.words = Some(PathBuf::from(value("--words")?)),
            "--scores" => play.scores = ScoresOption::File(PathBuf::from(value("--scores")?)),
            "--wpm" => {
                let parsed: f32 = number(value("--wpm")?, "--wpm", "a number from 1 to 500")?;
                if !(1.0..=500.0).contains(&parsed) {
                    return Err(invalid("--wpm", parsed, "a number from 1 to 500"));
                }
                wpm = Some(parsed);
            }
            "--accuracy" => {
                let parsed: f32 = number(
                    value("--accuracy")?,
                    "--accuracy",
                    "a percentage from 0 to 100",
                )?;
                if !(0.0..=100.0).contains(&parsed) {
                    return Err(invalid("--accuracy", parsed, "a percentage from 0 to 100"));
                }
                accuracy = Some(parsed);
            }
            "--runs" => {
                let parsed: u32 = number(value("--runs")?, "--runs", "a number from 1 to 100000")?;
                if !(1..=100_000).contains(&parsed) {
                    return Err(invalid("--runs", parsed, "a number from 1 to 100000"));
                }
                runs = Some(parsed);
            }
            other => return Err(CliError::UnknownArgument(other.to_string())),
        }
    }

    if simulate {
        return Ok(Command::Simulate(SimOptions {
            seed: play.seed.unwrap_or(1),
            words: play.words,
            wpm: wpm.unwrap_or(60.0),
            accuracy: accuracy.unwrap_or(95.0),
            runs: runs.unwrap_or(200),
        }));
    }
    for (flag, given) in [
        ("--wpm", wpm.is_some()),
        ("--accuracy", accuracy.is_some()),
        ("--runs", runs.is_some()),
    ] {
        if given {
            return Err(CliError::SimulateOnly(flag));
        }
    }
    Ok(Command::Play(play))
}

fn number<T: std::str::FromStr>(
    raw: OsString,
    flag: &'static str,
    expected: &'static str,
) -> Result<T, CliError> {
    let text = raw.to_str().ok_or(CliError::NotUnicode)?;
    text.trim().parse().map_err(|_| CliError::InvalidValue {
        flag,
        value: text.to_string(),
        expected,
    })
}

fn invalid(flag: &'static str, value: impl fmt::Display, expected: &'static str) -> CliError {
    CliError::InvalidValue {
        flag,
        value: value.to_string(),
        expected,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_strs(args: &[&str]) -> Result<Command, CliError> {
        parse(args.iter().map(OsString::from))
    }

    #[test]
    fn no_arguments_means_play_with_defaults() {
        assert_eq!(parse_strs(&[]), Ok(Command::Play(PlayOptions::default())));
    }

    #[test]
    fn play_options_are_read_in_both_forms() {
        let expected = Command::Play(PlayOptions {
            seed: Some(42),
            words: Some(PathBuf::from("my words.txt")),
            scores: ScoresOption::File(PathBuf::from("s.txt")),
            offline: false,
        });
        assert_eq!(
            parse_strs(&[
                "--seed",
                "42",
                "--words",
                "my words.txt",
                "--scores",
                "s.txt"
            ]),
            Ok(expected.clone())
        );
        assert_eq!(
            parse_strs(&["--seed=42", "--words=my words.txt", "--scores=s.txt"]),
            Ok(expected)
        );
        assert!(matches!(
            parse_strs(&["--offline"]),
            Ok(Command::Play(PlayOptions { offline: true, .. }))
        ));
        assert!(matches!(
            parse_strs(&["--no-scores"]),
            Ok(Command::Play(PlayOptions {
                scores: ScoresOption::Disabled,
                ..
            }))
        ));
    }

    #[test]
    fn help_and_version_win() {
        assert_eq!(parse_strs(&["--seed", "1", "-h"]), Ok(Command::Help));
        assert_eq!(parse_strs(&["--version"]), Ok(Command::Version));
    }

    #[test]
    fn simulate_takes_its_own_options() {
        assert_eq!(
            parse_strs(&[
                "--simulate",
                "--wpm",
                "80",
                "--accuracy=97.5",
                "--runs",
                "10"
            ]),
            Ok(Command::Simulate(SimOptions {
                seed: 1,
                words: None,
                wpm: 80.0,
                accuracy: 97.5,
                runs: 10,
            }))
        );
        assert_eq!(
            parse_strs(&["--wpm", "80"]),
            Err(CliError::SimulateOnly("--wpm"))
        );
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        assert_eq!(
            parse_strs(&["--frobnicate"]),
            Err(CliError::UnknownArgument("--frobnicate".into()))
        );
        assert_eq!(
            parse_strs(&["--seed"]),
            Err(CliError::MissingValue("--seed"))
        );
        assert!(matches!(
            parse_strs(&["--seed", "-3"]),
            Err(CliError::InvalidValue { flag: "--seed", .. })
        ));
        assert!(matches!(
            parse_strs(&["--seed", "99999999999999999999999"]),
            Err(CliError::InvalidValue { .. })
        ));
        for bad in ["0", "nan", "inf", "-5", "9999"] {
            assert!(
                matches!(
                    parse_strs(&["--simulate", "--wpm", bad]),
                    Err(CliError::InvalidValue { flag: "--wpm", .. })
                ),
                "--wpm {bad}"
            );
        }
        assert!(parse_strs(&["--simulate", "--accuracy", "101"]).is_err());
        assert!(parse_strs(&["--simulate", "--runs", "0"]).is_err());
        assert!(!CliError::MissingValue("--seed").to_string().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_arguments_are_rejected_politely() {
        use std::os::unix::ffi::OsStringExt;
        let junk = OsString::from_vec(vec![0x2d, 0x2d, 0xff, 0xfe]);
        assert_eq!(parse([junk.clone()]), Err(CliError::NotUnicode));
        // ...but a path may be any bytes.
        let parsed = parse([OsString::from("--words"), junk.clone()]);
        assert_eq!(
            parsed,
            Ok(Command::Play(PlayOptions {
                words: Some(PathBuf::from(junk)),
                ..PlayOptions::default()
            }))
        );
    }
}
