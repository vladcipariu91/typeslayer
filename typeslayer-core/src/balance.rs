//! Every tuning number in one place.
//!
//! Distances are normalised: an enemy spawns at `1.0` and reaches the player
//! at `0.0`. Speeds are in distance units per second.

// ----- time ---------------------------------------------------------------

/// The game advances in fixed steps of this length, so the frame rate of the
/// frontend never changes how a run plays out, and a run is exactly
/// reproducible from its seed and the tick each key was pressed on.
pub const TICKS_PER_SECOND: u32 = 60;
/// Length of one tick in seconds.
pub const TICK_SECONDS: f32 = 1.0 / TICKS_PER_SECOND as f32;
/// Largest amount of real time a single `update` will bank. Longer frames are
/// clamped, so a stalled frontend slows the game down instead of teleporting
/// enemies onto the player.
pub const MAX_STEP: f32 = 0.1;

// ----- player and levels ----------------------------------------------------

/// Player hit points at the start of a run.
pub const PLAYER_MAX_HP: i32 = 100;
/// The level goes up by one every this many seconds survived.
pub const LEVEL_SECONDS: f32 = 30.0;
/// Each new level raises maximum HP by this much and heals the same amount.
pub const LEVEL_HP_GAIN: i32 = 10;

// ----- the difficulty ramp --------------------------------------------------
//
// There are no rounds. Difficulty is a function of time survived, measured in
// "steps" of LEVEL_SECONDS (a fractional level, 0.0 at the start).

/// Quiet time before the first enemy.
pub const FIRST_SPAWN_DELAY: f32 = 2.0;
/// Enemies per second at the start.
pub const SPAWN_RATE_BASE: f32 = 0.42;
/// Extra enemies per second for each step, up to the knee...
pub const SPAWN_RATE_PER_STEP: f32 = 0.05;
/// ...which comes after this many steps. The opening ramp is steep so the
/// game gets interesting quickly...
pub const SPAWN_RATE_KNEE: f32 = 5.0;
/// ...and gentler after it, so that typing skill, not the clock, decides how
/// much longer a run lasts.
pub const SPAWN_RATE_LATE_STEP: f32 = 0.022;
/// Added on top: this times steps squared. Negligible for the first ten
/// minutes; it is what guarantees no run can last forever.
pub const SPAWN_RATE_CURVE: f32 = 0.0005;
/// Spawn intervals are multiplied by a random factor in this range.
pub const SPAWN_JITTER: (f32, f32) = (0.7, 1.3);
/// Seconds a Grunt needs to cross the field at the start.
pub const TRAVEL_BASE: f32 = 13.0;
/// Crossing time removed per step...
pub const TRAVEL_PER_STEP: f32 = 0.55;
/// ...down to this floor: words must stay readable.
pub const TRAVEL_MIN: f32 = 5.0;

// ----- medics ---------------------------------------------------------------

/// Seconds between Medics, drawn at random from this range.
pub const MEDIC_INTERVAL: (f32, f32) = (16.0, 26.0);
/// Hit points restored by typing a Medic's word.
pub const MEDIC_HEAL: i32 = 15;

// ----- bosses ---------------------------------------------------------------

/// Seconds of normal play before each boss. The clock stops while a boss is
/// on the field.
pub const BOSS_INTERVAL: f32 = 150.0;
/// Words needed to kill the first boss.
pub const BOSS_BASE_WORDS: u32 = 8;
/// Extra words for each later boss.
pub const BOSS_WORDS_STEP: u32 = 2;
/// Seconds the first boss needs to cross the field.
pub const BOSS_BASE_CROSSING: f32 = 36.0;
/// Crossing time removed for each later boss...
pub const BOSS_CROSSING_STEP: f32 = 4.0;
/// ...down to this floor.
pub const BOSS_MIN_CROSSING: f32 = 20.0;
/// Distance a boss is pushed back by each word.
pub const BOSS_KNOCKBACK: f32 = 0.03;
/// Seconds between the first boss's minions.
pub const BOSS_BASE_MINION_INTERVAL: f32 = 3.6;
/// Removed from that interval for each later boss...
pub const BOSS_MINION_INTERVAL_STEP: f32 = 0.4;
/// ...down to this floor.
pub const BOSS_MIN_MINION_INTERVAL: f32 = 2.0;
/// A boss stops summoning while this many other enemies are alive.
pub const BOSS_MAX_MINIONS: usize = 3;
/// Minion speed relative to a Grunt of the same moment.
pub const BOSS_MINION_SPEED: f32 = 0.8;
/// A boss that arrives takes this fraction of maximum HP, then leaves.
pub const BOSS_DAMAGE_FRACTION: f32 = 0.5;
/// Score for killing boss number `n` is `n * BOSS_BONUS`.
pub const BOSS_BONUS: u64 = 2500;

// ----- scoring --------------------------------------------------------------

/// Each kill in a row adds this much to the score multiplier...
pub const COMBO_STEP: f32 = 0.05;
/// ...until the combo reaches this many kills.
pub const COMBO_CAP: u32 = 40;

// ----- housekeeping ---------------------------------------------------------

/// How many random draws `pick_word` makes before settling for a fallback.
pub const WORD_PICK_ATTEMPTS: u32 = 24;
/// How many recently used words are kept out of rotation.
pub const RECENT_WORDS: usize = 40;
/// Undrained events are capped at this many; the oldest are dropped first.
pub const MAX_PENDING_EVENTS: usize = 512;

// A mistyped constant should fail the build, not a run.
const _: () = {
    assert!(SPAWN_JITTER.0 > 0.0 && SPAWN_JITTER.0 < SPAWN_JITTER.1);
    assert!(MEDIC_INTERVAL.0 > 0.0 && MEDIC_INTERVAL.0 < MEDIC_INTERVAL.1);
    assert!(PLAYER_MAX_HP > 0 && LEVEL_SECONDS > 0.0 && LEVEL_HP_GAIN >= 0);
    assert!(SPAWN_RATE_BASE > 0.0 && SPAWN_RATE_PER_STEP >= 0.0 && SPAWN_RATE_CURVE > 0.0);
    assert!(SPAWN_RATE_KNEE >= 0.0 && SPAWN_RATE_LATE_STEP >= 0.0);
    assert!(TRAVEL_MIN > 0.0 && TRAVEL_BASE >= TRAVEL_MIN);
    assert!(BOSS_BASE_WORDS >= 1 && BOSS_INTERVAL > 0.0 && BOSS_MIN_CROSSING > 0.0);
    assert!(BOSS_MIN_MINION_INTERVAL > 0.0);
    assert!(BOSS_DAMAGE_FRACTION > 0.0 && BOSS_DAMAGE_FRACTION <= 1.0);
    assert!(MAX_PENDING_EVENTS > 0 && WORD_PICK_ATTEMPTS > 0);
    assert!(TICKS_PER_SECOND > 0 && MAX_STEP >= TICK_SECONDS);
};
