//! Headless whole-run tests through the public API only.

use typeslayer_core::balance::PLAYER_MAX_HP;
use typeslayer_core::sim::{BotProfile, RunReport, simulate};
use typeslayer_core::{Game, GameEvent, Input, Phase, WordBank, seeded_rng};

use rand::RngExt;

const LIMIT: f32 = 1700.0;

fn bank() -> WordBank {
    WordBank::builtin().expect("built-in word list")
}

#[test]
fn every_run_ends_and_better_typing_lasts_longer() {
    let bank = bank();
    for seed in [1, 2, 3, 0xdead_beef] {
        let slow = simulate(&bank, seed, BotProfile::new(15.0, 0.9), LIMIT);
        let average = simulate(&bank, seed, BotProfile::new(60.0, 0.95), LIMIT);
        let fast = simulate(&bank, seed, BotProfile::new(130.0, 0.98), LIMIT);
        for report in [&slow, &average, &fast] {
            assert_eq!(report.outcome, Phase::Lost, "seed {seed}: {report:?}");
            assert_eq!(report.hp, 0);
            assert!(report.stats.damage_taken >= PLAYER_MAX_HP);
        }
        assert!(slow.stats.elapsed < average.stats.elapsed, "seed {seed}");
        assert!(average.stats.elapsed < fast.stats.elapsed, "seed {seed}");
        assert!(slow.stats.score < average.stats.score);
        assert!(average.stats.score < fast.stats.score);
        assert!(slow.level < fast.level);
        assert!(fast.stats.bosses_killed >= 1, "seed {seed}: {fast:?}");
        assert!(fast.stats.max_combo >= 20);
        assert!(fast.stats.healed > 0, "the bot should use Medics");
    }
}

#[test]
fn doing_nothing_loses_quickly() {
    let mut game = Game::new(bank(), 11);
    let mut events = Vec::new();
    while game.phase() == Phase::Playing && game.stats().elapsed < LIMIT {
        game.update(1.0 / 60.0);
        events.extend(game.drain_events());
    }
    assert_eq!(game.phase(), Phase::Lost);
    assert_eq!(game.stats().kills, 0);
    assert_eq!(game.stats().score, 0);
    assert!(game.stats().elapsed < 120.0);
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
            assert!(player.max_hp >= PLAYER_MAX_HP);
            let typed = game.typed();
            assert!(
                typed.is_empty() || game.enemies().iter().any(|e| e.word.starts_with(typed)),
                "typed {typed:?} matches nothing"
            );
            let stats = game.stats();
            assert!(stats.correct_keystrokes <= stats.keystrokes);
            assert!(stats.elapsed.is_finite() && stats.wpm().is_finite());
            assert!((0.0..=1.0).contains(&stats.accuracy()));
            assert!(game.level() >= 1);
            for enemy in game.enemies() {
                assert!(enemy.distance.is_finite() && (0.0..=1.0).contains(&enemy.lane));
                assert!(!enemy.word.is_empty() && enemy.words_left >= 1);
            }
            game.drain_events();
        }
    }
}

fn batch(bank: &WordBank, wpm: f32, accuracy: f32) -> Vec<RunReport> {
    (100..160u64)
        .map(|seed| simulate(bank, seed, BotProfile::new(wpm, accuracy), LIMIT))
        .collect()
}

fn median_seconds(runs: &[RunReport]) -> f32 {
    let mut seconds: Vec<f32> = runs.iter().map(|r| r.stats.elapsed).collect();
    seconds.sort_by(f32::total_cmp);
    seconds[seconds.len() / 2]
}

/// The balance target: a 60 WPM, 95% accurate player should usually last
/// three to five minutes. Bounds are loose on purpose; the exact figures are
/// in DECISIONS.md. Runs are seeded, so this cannot flake.
#[test]
fn balance_targets_hold() {
    let bank = bank();
    let average = batch(&bank, 60.0, 0.95);
    let lasting_three = average.iter().filter(|r| r.stats.elapsed >= 180.0).count();
    assert!(
        lasting_three * 10 >= average.len() * 8,
        "a 60 WPM player should usually last three minutes ({lasting_three}/{})",
        average.len()
    );
    let median = median_seconds(&average);
    assert!(
        (180.0..=300.0).contains(&median),
        "60 WPM median run is {median:.0}s"
    );

    let slow = median_seconds(&batch(&bank, 30.0, 0.95));
    let fast = median_seconds(&batch(&bank, 100.0, 0.97));
    assert!(
        slow >= 75.0,
        "a slow typist should still get some game: {slow:.0}s"
    );
    assert!(slow < median && median < fast);
    assert!(
        fast >= 360.0,
        "a fast typist should be rewarded: {fast:.0}s"
    );

    // Nobody plays forever: even an absurdly fast bot is ground down well
    // inside the longest replay the server will accept.
    let machine = batch(&bank, 280.0, 1.0);
    assert!(machine.iter().all(|r| r.outcome == Phase::Lost));
    assert!(median_seconds(&machine) < 1500.0);
}
