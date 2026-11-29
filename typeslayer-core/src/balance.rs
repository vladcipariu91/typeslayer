//! Every tuning number in one place.
//!
//! Distances are normalised: an enemy spawns at `1.0` and reaches the player
//! at `0.0`. Speeds are in distance units per second.

/// Player hit points at the start of a run.
pub const PLAYER_MAX_HP: i32 = 100;
/// Number of waves in a run; the last one is the boss.
pub const TOTAL_WAVES: u32 = 10;
/// The game advances in fixed steps of this length, so a run is exactly
/// reproducible from its seed and the tick each key was pressed on.
pub const TICKS_PER_SECOND: u32 = 60;
/// Length of one tick in seconds.
pub const TICK_SECONDS: f32 = 1.0 / TICKS_PER_SECOND as f32;
/// Identifies the rules a replay was recorded under. Bump it whenever a
/// change (balance, word list, game logic) would make an old replay play out
/// differently; a verifier only accepts replays of its own version.
pub const RULES_VERSION: u32 = 1;
/// Most inputs a run will record. Far beyond any real run; it only bounds
/// memory. A run that exceeds it can still be played but not replayed.
pub const MAX_REPLAY_INPUTS: usize = 50_000;
/// Longest run a verifier will re-simulate (20 minutes of play).
pub const MAX_REPLAY_TICKS: u32 = TICKS_PER_SECOND * 60 * 20;
/// A verified run faster than this on average is treated as a machine.
pub const MAX_PLAUSIBLE_WPM: f32 = 300.0;
/// Likewise if this many correct keys in a row...
pub const BURST_KEYS: usize = 30;
/// ...arrive within fewer than this many ticks (30 keys a second).
pub const BURST_MIN_TICKS: u32 = TICKS_PER_SECOND;

/// Largest time step a single `update` will simulate. Longer frames are
/// clamped, so a stalled frontend slows the game down instead of teleporting
/// enemies onto the player.
pub const MAX_STEP: f32 = 0.1;

/// Quiet time before the first wave.
pub const FIRST_WAVE_DELAY: f32 = 2.0;
/// Quiet time between waves.
pub const INTERMISSION: f32 = 3.0;
/// Roughly how long a normal wave keeps spawning, in seconds.
pub const WAVE_SPAWN_SECONDS: f32 = 24.0;
/// Enemies in wave 1.
pub const WAVE_BASE_COUNT: f32 = 10.0;
/// Extra enemies per wave after the first.
pub const WAVE_COUNT_STEP: f32 = 1.5;
/// Seconds a Grunt needs to cross the field in wave 1.
pub const WAVE_BASE_TRAVEL: f32 = 13.0;
/// Travel time removed per wave after the first.
pub const WAVE_TRAVEL_STEP: f32 = 0.6;
/// Spawn intervals are multiplied by a random factor in this range.
pub const SPAWN_JITTER: (f32, f32) = (0.7, 1.3);

/// Hit points restored when a wave is cleared.
pub const WAVE_HEAL: i32 = 10;
/// Score for clearing wave `n` is `n * WAVE_BONUS`.
pub const WAVE_BONUS: u64 = 250;
/// Score for killing the boss.
pub const BOSS_BONUS: u64 = 5000;

/// Words the boss must be hit with before it dies.
pub const BOSS_WORDS: u32 = 12;
/// Boss advance speed.
pub const BOSS_SPEED: f32 = 1.0 / 28.0;
/// Distance the boss is pushed back by each word.
pub const BOSS_KNOCKBACK: f32 = 0.03;
/// Seconds between boss minion spawns.
pub const BOSS_MINION_INTERVAL: f32 = 2.8;
/// The boss stops summoning while this many minions are alive.
pub const BOSS_MAX_MINIONS: usize = 3;
/// Minion speed relative to a late-wave Grunt.
pub const BOSS_MINION_SPEED: f32 = 0.8;

/// Each kill in a row adds this much to the score multiplier...
pub const COMBO_STEP: f32 = 0.05;
/// ...until the combo reaches this many kills.
pub const COMBO_CAP: u32 = 40;

/// How many random draws `pick_word` makes before settling for a fallback.
pub const WORD_PICK_ATTEMPTS: u32 = 24;
/// How many recently used words are kept out of rotation.
pub const RECENT_WORDS: usize = 40;
/// Undrained events are capped at this many; the oldest are dropped first.
pub const MAX_PENDING_EVENTS: usize = 512;

// A mistyped constant should fail the build, not a run.
const _: () = {
    assert!(SPAWN_JITTER.0 > 0.0 && SPAWN_JITTER.0 < SPAWN_JITTER.1);
    assert!(TOTAL_WAVES >= 2 && BOSS_WORDS >= 1 && PLAYER_MAX_HP > 0);
    assert!(MAX_STEP > 0.0 && WAVE_SPAWN_SECONDS > 0.0 && BOSS_MINION_INTERVAL > 0.0);
    assert!(MAX_PENDING_EVENTS > 0 && WORD_PICK_ATTEMPTS > 0);
    assert!(TICKS_PER_SECOND > 0 && MAX_STEP >= TICK_SECONDS && BURST_KEYS > 1);
};
