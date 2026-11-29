//! `--simulate`: plays many bot runs and summarises them, for balancing.

use typeslayer_core::sim::{BotProfile, RunReport, simulate};
use typeslayer_core::{Phase, WordBank};

use crate::cli::SimOptions;

/// Game-time cap per simulated run. A real run ends long before this.
const LIMIT_SECONDS: f32 = 1800.0;

/// Aggregate figures for a batch of runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub runs: usize,
    pub wins: usize,
    /// Runs that lasted at least three minutes (wins included).
    pub survived_three_minutes: usize,
    pub median_seconds: f32,
    pub shortest_seconds: f32,
    pub longest_seconds: f32,
    pub median_score: u64,
    pub mean_wpm: f32,
    /// How many runs ended on each wave, index 0 being wave 1.
    pub ended_on_wave: Vec<usize>,
}

/// Runs `options.runs` consecutive seeds starting at `options.seed`.
pub fn run_batch(bank: &WordBank, options: &SimOptions) -> Vec<RunReport> {
    let mut profile = BotProfile::new(options.wpm, options.accuracy / 100.0);
    profile.accuracy = profile.accuracy.clamp(0.0, 1.0);
    (0..options.runs)
        .map(|offset| {
            let seed = options.seed.wrapping_add(u64::from(offset));
            simulate(bank, seed, profile, LIMIT_SECONDS)
        })
        .collect()
}

pub fn summarize(reports: &[RunReport]) -> Summary {
    let mut seconds: Vec<f32> = reports.iter().map(|r| r.stats.elapsed).collect();
    seconds.sort_by(f32::total_cmp);
    let mut scores: Vec<u64> = reports.iter().map(|r| r.stats.score).collect();
    scores.sort_unstable();
    let waves = reports.iter().map(|r| r.wave).max().unwrap_or(0) as usize;
    let mut ended_on_wave = vec![0; waves];
    for report in reports {
        if let Some(slot) = ended_on_wave.get_mut((report.wave as usize).saturating_sub(1)) {
            *slot += 1;
        }
    }
    let middle = reports.len() / 2;
    Summary {
        runs: reports.len(),
        wins: reports.iter().filter(|r| r.outcome == Phase::Won).count(),
        survived_three_minutes: reports
            .iter()
            .filter(|r| r.outcome == Phase::Won || r.stats.elapsed >= 180.0)
            .count(),
        median_seconds: seconds.get(middle).copied().unwrap_or(0.0),
        shortest_seconds: seconds.first().copied().unwrap_or(0.0),
        longest_seconds: seconds.last().copied().unwrap_or(0.0),
        median_score: scores.get(middle).copied().unwrap_or(0),
        mean_wpm: if reports.is_empty() {
            0.0
        } else {
            reports.iter().map(|r| r.stats.wpm()).sum::<f32>() / reports.len() as f32
        },
        ended_on_wave,
    }
}

/// The text printed by `typeslayer --simulate`.
pub fn report(bank: &WordBank, options: &SimOptions) -> String {
    let summary = summarize(&run_batch(bank, options));
    let percent = |count: usize| {
        if summary.runs == 0 {
            0.0
        } else {
            100.0 * count as f32 / summary.runs as f32
        }
    };
    let clock = |seconds: f32| {
        let whole = seconds.max(0.0) as u32;
        format!("{}:{:02}", whole / 60, whole % 60)
    };
    let mut out = format!(
        "{} runs, seeds {}..{}, bot at {:.0} WPM and {:.1}% accuracy\n",
        summary.runs,
        options.seed,
        options.seed.wrapping_add(u64::from(options.runs)),
        options.wpm,
        options.accuracy,
    );
    out.push_str(&format!(
        "  won                  {:>5.1}%\n",
        percent(summary.wins)
    ));
    out.push_str(&format!(
        "  survived 3 minutes   {:>5.1}%\n",
        percent(summary.survived_three_minutes)
    ));
    out.push_str(&format!(
        "  run length           median {}  (shortest {}, longest {})\n",
        clock(summary.median_seconds),
        clock(summary.shortest_seconds),
        clock(summary.longest_seconds),
    ));
    out.push_str(&format!(
        "  median score         {}\n",
        summary.median_score
    ));
    out.push_str(&format!(
        "  measured speed       {:.0} WPM\n",
        summary.mean_wpm
    ));
    out.push_str("  ended on wave       ");
    for (index, count) in summary.ended_on_wave.iter().enumerate() {
        out.push_str(&format!(" {}:{}", index + 1, count));
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(wpm: f32, runs: u32) -> SimOptions {
        SimOptions {
            seed: 1,
            words: None,
            wpm,
            accuracy: 100.0,
            runs,
        }
    }

    #[test]
    fn summary_counts_wins_and_losses() {
        let bank = WordBank::builtin().expect("built-in word list");
        let strong = summarize(&run_batch(&bank, &options(150.0, 3)));
        assert_eq!((strong.runs, strong.wins), (3, 3));
        assert_eq!(strong.survived_three_minutes, 3);
        assert_eq!(strong.ended_on_wave.last(), Some(&3));
        assert!(strong.shortest_seconds <= strong.median_seconds);
        assert!(strong.median_seconds <= strong.longest_seconds);

        let weak = summarize(&run_batch(&bank, &options(8.0, 3)));
        assert_eq!(weak.wins, 0);
        assert!(weak.median_seconds < strong.median_seconds);
        assert!(weak.median_score < strong.median_score);
    }

    #[test]
    fn report_is_readable_and_handles_no_runs() {
        let bank = WordBank::builtin().expect("built-in word list");
        let text = report(&bank, &options(150.0, 2));
        assert!(text.contains("2 runs"), "{text}");
        assert!(text.contains("won                  100.0%"), "{text}");
        assert!(text.contains("ended on wave"), "{text}");

        let empty = summarize(&[]);
        assert_eq!((empty.runs, empty.wins, empty.median_score), (0, 0, 0));
        assert!(report(&bank, &options(60.0, 0)).contains("0 runs"));
    }
}
