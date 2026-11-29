//! Procedural wave generation: how many enemies, how fast, and which kinds.

use rand::{Rng, RngExt};

use crate::balance::{
    TOTAL_WAVES, WAVE_BASE_COUNT, WAVE_BASE_TRAVEL, WAVE_COUNT_STEP, WAVE_SPAWN_SECONDS,
    WAVE_TRAVEL_STEP,
};
use crate::enemy::EnemyKind;
use crate::words::Difficulty;

/// Difficulty numbers for one normal wave.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WavePlan {
    /// Enemies spawned over the wave.
    pub count: u32,
    /// Mean seconds between spawns.
    pub spawn_interval: f32,
    /// Speed of a Grunt in this wave, in distance per second.
    pub base_speed: f32,
}

/// Whether `wave` (1-based) is the boss wave.
pub fn is_boss_wave(wave: u32) -> bool {
    wave >= TOTAL_WAVES
}

/// The plan for a 1-based wave number. Difficulty stops rising after the last
/// normal wave, so the boss's minions use late-game numbers.
pub fn plan(wave: u32) -> WavePlan {
    let last_normal = TOTAL_WAVES.saturating_sub(1).max(1);
    let step = (wave.clamp(1, last_normal) - 1) as f32;
    let count = (WAVE_BASE_COUNT + WAVE_COUNT_STEP * step).max(1.0);
    let travel = (WAVE_BASE_TRAVEL - WAVE_TRAVEL_STEP * step).max(2.0);
    WavePlan {
        count: count as u32,
        spawn_interval: WAVE_SPAWN_SECONDS / count.floor(),
        base_speed: 1.0 / travel,
    }
}

/// Relative spawn weights for a wave. New kinds unlock as the run goes on.
pub fn kind_weights(wave: u32) -> [(EnemyKind, u32); 5] {
    let unlocked = |from: u32, weight: u32| if wave >= from { weight } else { 0 };
    [
        (EnemyKind::Grunt, 6),
        (EnemyKind::Runner, unlocked(2, 1 + wave / 3)),
        (EnemyKind::Brute, unlocked(3, 1 + wave / 4)),
        (EnemyKind::Lurker, unlocked(4, 1 + wave / 4)),
        (EnemyKind::Splitter, unlocked(5, 1 + wave / 5)),
    ]
}

/// Picks the kind of the next enemy in a normal wave.
pub(crate) fn pick_kind(wave: u32, rng: &mut impl Rng) -> EnemyKind {
    let weights = kind_weights(wave);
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

/// Picks the word tier for an enemy. Grunt words lengthen wave by wave.
pub(crate) fn word_tier(kind: EnemyKind, wave: u32, rng: &mut impl Rng) -> Difficulty {
    if let Some(tier) = kind.fixed_tier() {
        return tier;
    }
    let step = wave.saturating_sub(1) as f64;
    let hard = ((step - 5.0) * 0.1).clamp(0.0, 0.3);
    let medium = (step * 0.15).clamp(0.0, 0.9 - hard);
    let roll: f64 = rng.random();
    if roll < hard {
        Difficulty::Hard
    } else if roll < hard + medium {
        Difficulty::Medium
    } else {
        Difficulty::Easy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seeded_rng;

    #[test]
    fn difficulty_rises_every_wave() {
        for wave in 1..TOTAL_WAVES - 1 {
            let (a, b) = (plan(wave), plan(wave + 1));
            assert!(b.count >= a.count, "wave {wave}: count");
            assert!(b.spawn_interval < a.spawn_interval, "wave {wave}: rate");
            assert!(b.base_speed > a.base_speed, "wave {wave}: speed");
        }
        assert_eq!(plan(TOTAL_WAVES), plan(TOTAL_WAVES - 1));
        assert_eq!(plan(0), plan(1));
    }

    #[test]
    fn kinds_unlock_over_time() {
        let unlocked = |wave| {
            kind_weights(wave)
                .iter()
                .filter(|(_, weight)| *weight > 0)
                .count()
        };
        assert_eq!(unlocked(1), 1);
        assert_eq!(unlocked(2), 2);
        assert_eq!(unlocked(5), 5);
        let mut rng = seeded_rng(1);
        assert!((0..50).all(|_| pick_kind(1, &mut rng) == EnemyKind::Grunt));
    }

    #[test]
    fn grunt_words_get_longer() {
        let mut rng = seeded_rng(3);
        let hard_share = |wave, rng: &mut crate::GameRng| {
            (0..400)
                .filter(|_| word_tier(EnemyKind::Grunt, wave, rng) != Difficulty::Easy)
                .count()
        };
        assert_eq!(hard_share(1, &mut rng), 0);
        assert!(hard_share(9, &mut rng) > hard_share(3, &mut rng));
        assert_eq!(word_tier(EnemyKind::Brute, 1, &mut rng), Difficulty::Hard);
    }
}
