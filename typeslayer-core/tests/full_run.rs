//! Headless whole-run tests through the public API only.

use typeslayer_core::balance::{PLAYER_MAX_HP, TOTAL_WAVES};
use typeslayer_core::sim::{BotProfile, simulate};
use typeslayer_core::{Game, GameEvent, Input, Phase, WordBank, seeded_rng};

use rand::RngExt;

const LIMIT: f32 = 1200.0;

fn bank() -> WordBank {
    WordBank::builtin().expect("built-in word list")
}

#[test]
fn a_fast_accurate_typist_wins_a_full_seeded_run() {
    let bank = bank();
    for seed in [1, 2, 3, 0xdead_beef] {
        let report = simulate(&bank, seed, BotProfile::new(140.0, 1.0), LIMIT);
        assert_eq!(report.outcome, Phase::Won, "seed {seed}: {report:?}");
        assert_eq!(report.wave, TOTAL_WAVES);
        assert_eq!(report.stats.waves_cleared, TOTAL_WAVES);
        assert!(report.hp > 0);
        assert!(report.stats.kills > 100, "{report:?}");
        assert!(report.stats.score > 10_000, "{report:?}");
        assert_eq!(report.stats.accuracy(), 1.0);
        assert!(report.stats.max_combo >= 20);
        // "A full run of about five minutes."
        assert!(
            (240.0..=360.0).contains(&report.stats.elapsed),
            "seed {seed}: run took {:.0}s",
            report.stats.elapsed
        );
    }
}

#[test]
fn a_slow_typist_loses_a_full_seeded_run() {
    let bank = bank();
    for seed in [1, 2, 3] {
        let report = simulate(&bank, seed, BotProfile::new(12.0, 0.9), LIMIT);
        assert_eq!(report.outcome, Phase::Lost, "seed {seed}: {report:?}");
        assert_eq!(report.hp, 0);
        assert!(report.wave < TOTAL_WAVES);
        assert!(report.stats.damage_taken >= PLAYER_MAX_HP);
        assert!(report.stats.accuracy() < 1.0);
    }
}

#[test]
fn doing_nothing_loses() {
    let mut game = Game::new(bank(), 11);
    let mut events = Vec::new();
    while game.phase() == Phase::Playing && game.stats().elapsed < LIMIT {
        game.update(1.0 / 60.0);
        events.extend(game.drain_events());
    }
    assert_eq!(game.phase(), Phase::Lost);
    assert_eq!(game.stats().kills, 0);
    assert_eq!(game.stats().score, 0);
    assert_eq!(events.last(), Some(&GameEvent::Lost));
    let hits = events
        .iter()
        .filter(|e| matches!(e, GameEvent::PlayerHit { .. }))
        .count();
    assert!(hits >= 10);
}

#[test]
fn runs_are_reproducible_from_their_seed() {
    let bank = bank();
    let profile = BotProfile::new(70.0, 0.93);
    let a = simulate(&bank, 2024, profile, LIMIT);
    let b = simulate(&bank, 2024, profile, LIMIT);
    let c = simulate(&bank, 2025, profile, LIMIT);
    assert_eq!(a, b);
    assert_ne!(a.stats, c.stats);
}

#[test]
fn the_time_limit_stops_an_unfinished_run() {
    let report = simulate(&bank(), 5, BotProfile::new(140.0, 1.0), 20.0);
    assert_eq!(report.outcome, Phase::Playing);
    assert!(report.stats.elapsed >= 20.0 && report.stats.elapsed < 21.0);
}

/// Hammer the game with nonsense: arbitrary characters, editing keys and
/// broken time steps. Nothing may panic and the invariants must hold.
#[test]
fn garbage_input_never_panics_or_breaks_invariants() {
    let bank = bank();
    let keys = [
        'a',
        'e',
        's',
        't',
        'Z',
        ' ',
        '\t',
        '\n',
        '\0',
        '7',
        'ß',
        'é',
        '字',
        '\u{1f600}',
        '\u{7f}',
    ];
    let steps = [
        0.016,
        0.0,
        -3.0,
        5.0e9,
        f32::NAN,
        f32::INFINITY,
        f32::MIN_POSITIVE,
        0.1,
    ];
    for seed in 0..6u64 {
        let mut rng = seeded_rng(seed);
        let mut game = Game::new(bank.clone(), seed);
        for _ in 0..60_000 {
            match rng.random_range(0..10u32) {
                0 => game.handle_input(Input::Backspace),
                1 => game.handle_input(Input::Clear),
                2..=6 => {
                    let c = keys[rng.random_range(0..keys.len())];
                    game.handle_input(Input::Char(c));
                }
                _ => {
                    let dt = steps[rng.random_range(0..steps.len())];
                    game.update(dt);
                }
            }
            let player = game.player();
            assert!((0..=player.max_hp).contains(&player.hp));
            let typed = game.typed();
            assert!(
                typed.is_empty() || game.enemies().iter().any(|e| e.word.starts_with(typed)),
                "typed {typed:?} matches nothing"
            );
            let stats = game.stats();
            assert!(stats.correct_keystrokes <= stats.keystrokes);
            assert!(stats.elapsed.is_finite() && stats.wpm().is_finite());
            assert!((0.0..=1.0).contains(&stats.accuracy()));
            for enemy in game.enemies() {
                assert!(enemy.distance.is_finite() && (0.0..=1.0).contains(&enemy.lane));
                assert!(!enemy.word.is_empty() && enemy.words_left >= 1);
            }
            game.drain_events();
        }
    }
}

/// The balance target from the brief: a 60 WPM, 95% accurate player should
/// usually last three to five minutes. Bounds are loose on purpose; the exact
/// figures are in DECISIONS.md. Runs are seeded, so this cannot flake.
#[test]
fn balance_targets_hold() {
    let bank = bank();
    let batch = |wpm: f32, accuracy: f32| -> Vec<_> {
        (100..160u64)
            .map(|seed| simulate(&bank, seed, BotProfile::new(wpm, accuracy), LIMIT))
            .collect()
    };
    let share = |runs: &[typeslayer_core::sim::RunReport],
                 pred: &dyn Fn(&typeslayer_core::sim::RunReport) -> bool| {
        runs.iter().filter(|r| pred(r)).count() as f32 / runs.len() as f32
    };
    let won = |r: &typeslayer_core::sim::RunReport| r.outcome == Phase::Won;

    let average = batch(60.0, 0.95);
    assert!(
        share(&average, &|r| r.stats.elapsed >= 180.0) >= 0.9,
        "a 60 WPM player should usually last three minutes"
    );
    assert!(
        average.iter().all(|r| r.stats.elapsed <= 345.0),
        "no run should drag on much past five minutes"
    );
    let wins = share(&average, &won);
    assert!(
        (0.2..=0.75).contains(&wins),
        "60 WPM should win sometimes, not always: {wins}"
    );

    assert!(
        share(&batch(90.0, 0.97), &won) >= 0.95,
        "a fast typist should win"
    );
    assert_eq!(
        share(&batch(35.0, 0.95), &won),
        0.0,
        "a slow typist should not"
    );
    assert!(
        share(&batch(35.0, 0.95), &|r| r.stats.elapsed >= 120.0) >= 0.9,
        "but a slow typist should still get a couple of minutes of game"
    );
}
