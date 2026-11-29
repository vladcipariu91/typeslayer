//! Enemies and their behaviour.

use crate::words::Difficulty;

/// Stable identifier for an enemy within one run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EnemyId(pub u32);

/// What an enemy is. Behaviour differences live in the methods below and in
/// `Game` (splitting on death, the boss's word queue and minions).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EnemyKind {
    /// Walks straight at you at a steady pace.
    Grunt,
    /// Short word, very fast, light hit.
    Runner,
    /// Long word, slow, heavy hit.
    Brute,
    /// Creeps, then lunges, in a repeating cycle.
    Lurker,
    /// Splits into two Shards when killed.
    Splitter,
    /// Fast fragment left behind by a Splitter.
    Shard,
    /// Takes many words to kill, summons minions, and takes a large share of
    /// the player's health if it arrives.
    Boss,
    /// Not an enemy: carries a medical word. Typing it restores health; if it
    /// reaches the bottom it simply leaves.
    Medic,
}

/// Length of one Lurker creep-and-lunge cycle, in seconds.
const LURKER_CYCLE: f32 = 2.4;
/// How much of the cycle is spent creeping.
const LURKER_CREEP: f32 = 1.5;
const LURKER_CREEP_FACTOR: f32 = 0.2;
const LURKER_LUNGE_FACTOR: f32 = 2.6;

impl EnemyKind {
    /// Every kind, for iteration in frontends and tests.
    pub const ALL: [EnemyKind; 8] = [
        EnemyKind::Grunt,
        EnemyKind::Runner,
        EnemyKind::Brute,
        EnemyKind::Lurker,
        EnemyKind::Splitter,
        EnemyKind::Shard,
        EnemyKind::Boss,
        EnemyKind::Medic,
    ];

    /// Display name.
    pub fn name(self) -> &'static str {
        match self {
            EnemyKind::Grunt => "Grunt",
            EnemyKind::Runner => "Runner",
            EnemyKind::Brute => "Brute",
            EnemyKind::Lurker => "Lurker",
            EnemyKind::Splitter => "Splitter",
            EnemyKind::Shard => "Shard",
            EnemyKind::Boss => "Boss",
            EnemyKind::Medic => "Medic",
        }
    }

    /// Whether this is something to fight, as opposed to a pickup.
    pub fn is_hostile(self) -> bool {
        self != EnemyKind::Medic
    }

    /// Damage dealt on arrival. A boss ignores this and takes a fraction of
    /// maximum health instead; a Medic deals none.
    pub fn damage(self) -> i32 {
        match self {
            EnemyKind::Grunt => 10,
            EnemyKind::Runner => 6,
            EnemyKind::Brute => 20,
            EnemyKind::Lurker => 12,
            EnemyKind::Splitter => 12,
            EnemyKind::Shard => 5,
            EnemyKind::Boss => 50,
            EnemyKind::Medic => 0,
        }
    }

    /// Score per letter of the word, before the combo multiplier.
    pub fn score_per_letter(self) -> u64 {
        match self {
            EnemyKind::Grunt => 10,
            EnemyKind::Runner => 14,
            EnemyKind::Brute => 12,
            EnemyKind::Lurker => 14,
            EnemyKind::Splitter => 12,
            EnemyKind::Shard => 8,
            EnemyKind::Boss => 20,
            EnemyKind::Medic => 6,
        }
    }

    /// Speed multiplier at a given age. This is where movement patterns
    /// differ: most kinds are constant, the Lurker alternates creep and lunge.
    pub fn speed_factor(self, age: f32) -> f32 {
        match self {
            EnemyKind::Grunt | EnemyKind::Boss => 1.0,
            EnemyKind::Runner => 1.7,
            EnemyKind::Brute => 0.6,
            EnemyKind::Splitter => 0.8,
            EnemyKind::Shard => 1.3,
            EnemyKind::Medic => 1.2,
            EnemyKind::Lurker => {
                if age.rem_euclid(LURKER_CYCLE) < LURKER_CREEP {
                    LURKER_CREEP_FACTOR
                } else {
                    LURKER_LUNGE_FACTOR
                }
            }
        }
    }

    /// Average of [`Self::speed_factor`] over time.
    pub fn mean_speed_factor(self) -> f32 {
        match self {
            EnemyKind::Lurker => {
                (LURKER_CREEP * LURKER_CREEP_FACTOR
                    + (LURKER_CYCLE - LURKER_CREEP) * LURKER_LUNGE_FACTOR)
                    / LURKER_CYCLE
            }
            other => other.speed_factor(0.0),
        }
    }

    /// The word tier this kind always uses, if it has a fixed one. Grunts
    /// have none (their words get harder as the run goes on) and Medics draw
    /// from the medical words instead.
    pub(crate) fn fixed_tier(self) -> Option<Difficulty> {
        match self {
            EnemyKind::Grunt | EnemyKind::Medic => None,
            EnemyKind::Runner | EnemyKind::Shard => Some(Difficulty::Easy),
            EnemyKind::Lurker | EnemyKind::Splitter => Some(Difficulty::Medium),
            EnemyKind::Brute | EnemyKind::Boss => Some(Difficulty::Hard),
        }
    }
}

/// One enemy on the field.
#[derive(Debug, Clone, PartialEq)]
pub struct Enemy {
    pub id: EnemyId,
    pub kind: EnemyKind,
    /// The word that must be typed to hit this enemy.
    pub word: String,
    /// Horizontal position, `0.0` (left) to `1.0` (right).
    pub lane: f32,
    /// Distance from the player: `1.0` at spawn, `0.0` on arrival.
    pub distance: f32,
    /// Words still needed to kill it, including the current one. `1` for
    /// everything except the boss.
    pub words_left: u32,
    pub(crate) speed: f32,
    pub(crate) age: f32,
    /// Bosses only: which boss of the run this is (1-based), else 0.
    pub(crate) boss_number: u32,
    /// Bosses only: seconds until the next minion, and between minions.
    pub(crate) minion_timer: f32,
    pub(crate) minion_interval: f32,
}

impl Enemy {
    /// Moves the enemy for `dt` seconds.
    pub(crate) fn advance(&mut self, dt: f32) {
        self.age += dt;
        self.distance -= self.speed * self.kind.speed_factor(self.age) * dt;
    }

    /// Estimated seconds until arrival, using the kind's average speed.
    pub fn eta(&self) -> f32 {
        let speed = self.speed * self.kind.mean_speed_factor();
        if speed <= f32::EPSILON {
            f32::INFINITY
        } else {
            self.distance.max(0.0) / speed
        }
    }

    /// Whether the enemy has reached the player.
    pub fn has_arrived(&self) -> bool {
        self.distance <= 0.0
    }
}
