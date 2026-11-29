//! `--simulate`: plays many bot runs and summarises them, for balancing.

use typeslayer_core::WordBank;
use typeslayer_core::sim::{BotProfile, RunReport, simulate};

use crate::cli::SimOptions;

/// Game-time cap per simulated run. A real run ends long before this.
const LIMIT_SECONDS: f32 = 1800.0;

/// Aggregate figures for a batch of runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub runs: usize,
    /// Runs that lasted at least three minutes.
    pub lasted_three_minutes: usize,
    /// Runs that lasted at least five minutes.
    pub lasted_five_minutes: usize,
    pub median_seconds: f32,
    pub shortest_seconds: f32,
    pub longest_seconds: f32,
    pub median_level: u32,
    pub median_score: u64,
    pub median_bosses_killed: u32,
    pub mean_wpm: f32,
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

fn median<T: Copy + Default>(
    mut values: Vec<T>,
    compare: impl Fn(&T, &T) -> std::cmp::Ordering,
) -> T {
    values.sort_by(compare);
    values.get(values.len() / 2).copied().unwrap_or_default()
}

pub fn summarize(reports: &[RunReport]) -> Summary {
    let mut seconds: Vec<f32> = reports.iter().map(|r| r.stats.elapsed).collect();
    seconds.sort_by(f32::total_cmp);
    let lasted = |limit: f32| reports.iter().filter(|r| r.stats.elapsed >= limit).count();
    Summary {
        runs: reports.len(),
        lasted_three_minutes: lasted(180.0),
        lasted_five_minutes: lasted(300.0),
        median_seconds: seconds.get(seconds.len() / 2).copied().unwrap_or(0.0),
        shortest_seconds: seconds.first().copied().unwrap_or(0.0),
        longest_seconds: seconds.last().copied().unwrap_or(0.0),
        median_level: median(reports.iter().map(|r| r.level).collect(), u32::cmp),
        median_score: median(reports.iter().map(|r| r.stats.score).collect(), u64::cmp),
        median_bosses_killed: median(
            reports.iter().map(|r| r.stats.bosses_killed).collect(),
            u32::cmp,
        ),
        mean_wpm: if reports.is_empty() {
            0.0
        } else {
            reports.iter().map(|r| r.stats.wpm()).sum::<f32>() / reports.len() as f32
        },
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
        "  lasted 3 minutes     {:>5.1}%\n",
        percent(summary.lasted_three_minutes)
    ));
    out.push_str(&format!(
        "  lasted 5 minutes     {:>5.1}%\n",
        percent(summary.lasted_five_minutes)
    ));
    out.push_str(&format!(
        "  run length           median {}  (shortest {}, longest {})\n",
        clock(summary.median_seconds),
        clock(summary.shortest_seconds),
        clock(summary.longest_seconds),
    ));
    out.push_str(&format!(
        "  median level         {}\n",
        summary.median_level
    ));
    out.push_str(&format!(
        "  median score         {}\n",
        summary.median_score
    ));
    out.push_str(&format!(
        "  median bosses killed {}\n",
        summary.median_bosses_killed
    ));
    out.push_str(&format!(
        "  measured speed       {:.0} WPM\n",
        summary.mean_wpm
    ));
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
    fn summary_separates_strong_and_weak_typists() {
        let bank = WordBank::builtin().expect("built-in word list");
        let strong = summarize(&run_batch(&bank, &options(150.0, 3)));
        assert_eq!(strong.runs, 3);
        assert_eq!(strong.lasted_three_minutes, 3);
        assert!(strong.shortest_seconds <= strong.median_seconds);
        assert!(strong.median_seconds <= strong.longest_seconds);
        assert!(strong.median_bosses_killed >= 1);

        let weak = summarize(&run_batch(&bank, &options(8.0, 3)));
        assert_eq!(weak.lasted_three_minutes, 0);
        assert!(weak.median_seconds < strong.median_seconds);
        assert!(weak.median_score < strong.median_score);
        assert!(weak.median_level < strong.median_level);
    }

    #[test]
    fn report_is_readable_and_handles_no_runs() {
        let bank = WordBank::builtin().expect("built-in word list");
        let text = report(&bank, &options(150.0, 2));
        assert!(text.contains("2 runs"), "{text}");
        assert!(text.contains("lasted 3 minutes     100.0%"), "{text}");
        assert!(text.contains("median level"), "{text}");

        let empty = summarize(&[]);
        assert_eq!(
            (empty.runs, empty.median_level, empty.median_score),
            (0, 0, 0)
        );
        assert!(report(&bank, &options(60.0, 0)).contains("0 runs"));
    }
}
