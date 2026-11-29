//! The difficulty ramp: how hard the game is after a given time survived.
//!
//! There are no rounds. Everything here is a pure function of elapsed play
//! time (or of the level derived from it), so difficulty rises smoothly and
//! two runs of the same length always face the same pressure.

use rand::{Rng, RngExt};

use crate::balance::{
    BOSS_BASE_CROSSING, BOSS_BASE_MINION_INTERVAL, BOSS_BASE_WORDS, BOSS_CROSSING_STEP,
    BOSS_MIN_CROSSING, BOSS_MIN_MINION_INTERVAL, BOSS_MINION_INTERVAL_STEP, BOSS_WORDS_STEP,
    LEVEL_SECONDS, SPAWN_RATE_BASE, SPAWN_RATE_CURVE, SPAWN_RATE_KNEE, SPAWN_RATE_LATE_STEP,
    SPAWN_RATE_PER_STEP, TRAVEL_BASE, TRAVEL_MIN, TRAVEL_PER_STEP,
};
use crate::enemy::EnemyKind;
use crate::words::Difficulty;

/// Elapsed time as a fractional number of levels: `0.0` at the start.
fn steps(elapsed: f32) -> f32 {
    if elapsed.is_finite() {
        elapsed.max(0.0) / LEVEL_SECONDS
    } else {
        0.0
    }
}

/// The level reached after `elapsed` seconds. Starts at 1.
pub fn level_at(elapsed: f32) -> u32 {
    1 + steps(elapsed) as u32
}

/// Mean seconds between enemy spawns.
pub fn spawn_interval(elapsed: f32) -> f32 {
    let d = steps(elapsed);
    let early = d.min(SPAWN_RATE_KNEE);
    let late = (d - SPAWN_RATE_KNEE).max(0.0);
    let rate = SPAWN_RATE_BASE
        + SPAWN_RATE_PER_STEP * early
        + SPAWN_RATE_LATE_STEP * late
        + SPAWN_RATE_CURVE * d * d;
    1.0 / rate
}

/// Speed of a Grunt, in distance per second.
pub fn base_speed(elapsed: f32) -> f32 {
    1.0 / (TRAVEL_BASE - TRAVEL_PER_STEP * steps(elapsed)).max(TRAVEL_MIN)
}

/// Relative spawn weights at a level. New kinds unlock as the run goes on and
/// then crowd out the plain Grunt.
pub fn kind_weights(level: u32) -> [(EnemyKind, u32); 5] {
    let unlocked = |from: u32, weight: u32| if level >= from { weight } else { 0 };
    [
        (EnemyKind::Grunt, 6),
        (EnemyKind::Runner, unlocked(2, 1 + level / 4)),
        (EnemyKind::Brute, unlocked(3, 1 + level / 6)),
        (EnemyKind::Lurker, unlocked(4, 1 + level / 6)),
        (EnemyKind::Splitter, unlocked(5, 1 + level / 8)),
    ]
}

/// Picks the kind of the next ordinary enemy.
pub(crate) fn pick_kind(level: u32, rng: &mut impl Rng) -> EnemyKind {
    let weights = kind_weights(level);
    let total: u32 = weights.iter().map(|(_, w)| w).sum();
    if total == 0 {
        return EnemyKind::Grunt;
    }
    let mut roll = rng.random_range(0..total);
    for (kind, weight) in weights {
        if roll < weight {
            return kind;
        }
        roll -= weight;
    }
    EnemyKind::Grunt
}

/// Picks the word tier for a Grunt: its words lengthen as time passes.
pub(crate) fn grunt_tier(elapsed: f32, rng: &mut impl Rng) -> Difficulty {
    let d = f64::from(steps(elapsed));
    let hard = ((d - 5.0) * 0.08).clamp(0.0, 0.5);
    let medium = (d * 0.15).clamp(0.0, 0.9 - hard);
    let roll: f64 = rng.random();
    if roll < hard {
        Difficulty::Hard
    } else if roll < hard + medium {
        Difficulty::Medium
    } else {
        Difficulty::Easy
    }
}

/// The numbers for one boss.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BossPlan {
    /// Words needed to kill it.
    pub words: u32,
    /// Advance speed, in distance per second.
    pub speed: f32,
    /// Seconds between the minions it summons.
    pub minion_interval: f32,
}

/// The plan for the `number`-th boss of a run (1-based). Each is tougher than
/// the last until the floors are reached; after that only the word count
/// keeps growing.
pub fn boss_plan(number: u32) -> BossPlan {
    let later = number.saturating_sub(1);
    let crossing = (BOSS_BASE_CROSSING - BOSS_CROSSING_STEP * later as f32).max(BOSS_MIN_CROSSING);
    BossPlan {
        words: BOSS_BASE_WORDS.saturating_add(BOSS_WORDS_STEP.saturating_mul(later)),
        speed: 1.0 / crossing,
        minion_interval: (BOSS_BASE_MINION_INTERVAL - BOSS_MINION_INTERVAL_STEP * later as f32)
            .max(BOSS_MIN_MINION_INTERVAL),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seeded_rng;

    #[test]
    fn levels_follow_the_clock() {
        assert_eq!(level_at(0.0), 1);
        assert_eq!(level_at(LEVEL_SECONDS - 0.01), 1);
        assert_eq!(level_at(LEVEL_SECONDS), 2);
        assert_eq!(level_at(LEVEL_SECONDS * 9.5), 10);
        assert_eq!(level_at(-5.0), 1);
        assert_eq!(level_at(f32::NAN), 1);
    }

    #[test]
    fn difficulty_only_ever_rises() {
        let mut previous = (spawn_interval(0.0), base_speed(0.0));
        for second in 1..=1800 {
            let now = (spawn_interval(second as f32), base_speed(second as f32));
            assert!(now.0 < previous.0, "spawn rate stalled at {second}s");
            assert!(now.1 >= previous.1, "speed fell at {second}s");
            previous = now;
        }
        // Speed has a floor on crossing time so words stay readable...
        assert!((base_speed(1.0e6) - 1.0 / TRAVEL_MIN).abs() < 1e-6);
        // ...but the spawn rate does not, so every run ends.
        assert!(spawn_interval(1800.0) < 0.4);
        assert!(spawn_interval(f32::INFINITY).is_finite());
    }

    #[test]
    fn kinds_unlock_over_time() {
        let unlocked = |level| {
            kind_weights(level)
                .iter()
                .filter(|(_, weight)| *weight > 0)
                .count()
        };
        assert_eq!(unlocked(1), 1);
        assert_eq!(unlocked(2), 2);
        assert_eq!(unlocked(5), 5);
        let mut rng = seeded_rng(1);
        assert!((0..50).all(|_| pick_kind(1, &mut rng) == EnemyKind::Grunt));
        let late: Vec<_> = (0..200).map(|_| pick_kind(12, &mut rng)).collect();
        for kind in [
            EnemyKind::Runner,
            EnemyKind::Brute,
            EnemyKind::Lurker,
            EnemyKind::Splitter,
        ] {
            assert!(late.contains(&kind), "{kind:?} never appeared");
        }
    }

    #[test]
    fn grunt_words_get_longer() {
        let mut rng = seeded_rng(3);
        let not_easy = |elapsed, rng: &mut crate::GameRng| {
            (0..400)
                .filter(|_| grunt_tier(elapsed, rng) != Difficulty::Easy)
                .count()
        };
        assert_eq!(not_easy(0.0, &mut rng), 0);
        assert!(not_easy(240.0, &mut rng) > not_easy(60.0, &mut rng));
    }

    #[test]
    fn each_boss_is_tougher_until_the_floors() {
        let first = boss_plan(1);
        assert_eq!(first.words, BOSS_BASE_WORDS);
        assert!((first.speed - 1.0 / BOSS_BASE_CROSSING).abs() < 1e-6);
        assert_eq!(boss_plan(0), first);
        for number in 1..40 {
            let (a, b) = (boss_plan(number), boss_plan(number + 1));
            assert!(b.words > a.words);
            assert!(b.speed >= a.speed);
            assert!(b.minion_interval <= a.minion_interval);
        }
        let late = boss_plan(1000);
        assert!((late.speed - 1.0 / BOSS_MIN_CROSSING).abs() < 1e-6);
        assert_eq!(late.minion_interval, BOSS_MIN_MINION_INTERVAL);
        assert!(boss_plan(u32::MAX).words >= late.words);
    }
}
