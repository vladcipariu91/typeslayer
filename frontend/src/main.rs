//! Temporary headless frontend: plays one simulated run and prints the
//! result. Replaced by the ratatui interface in the next step.

use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use typeslayer_core::WordBank;
use typeslayer_core::sim::{BotProfile, simulate};

fn main() -> ExitCode {
    let bank = match WordBank::builtin() {
        Ok(bank) => bank,
        Err(error) => {
            eprintln!("typeslayer: built-in word list: {error}");
            return ExitCode::FAILURE;
        }
    };
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let report = simulate(&bank, seed, BotProfile::new(60.0, 0.95), 900.0);
    println!(
        "seed {seed}: {:?} on wave {} after {:.0}s, score {}, {:.0} wpm, {:.0}% accuracy",
        report.outcome,
        report.wave,
        report.stats.elapsed,
        report.stats.score,
        report.stats.wpm(),
        report.stats.accuracy() * 100.0
    );
    ExitCode::SUCCESS
}
