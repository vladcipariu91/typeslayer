//! Typeslayer game logic.
//!
//! This crate is pure: no files, no terminal, no clock, no global randomness.
//! Time enters as the `dt` passed to [`Game::update`] and randomness comes
//! from the seed passed to [`Game::new`], so any frontend (terminal, mobile,
//! a test) can drive it and every run is reproducible.

pub mod balance;
pub mod daily;
pub mod enemy;
pub mod error;
pub mod game;
pub mod ramp;
pub mod replay;
pub mod sim;
pub mod words;

pub use daily::{Date, ranked_seed};
pub use enemy::{Enemy, EnemyId, EnemyKind};
pub use error::{InvalidWord, WordListError};
pub use game::{Game, GameEvent, Input, Phase, Player, Progress, Stats};
pub use replay::{Replay, ReplayError, Verified};
pub use words::{Difficulty, WordBank};

use rand::SeedableRng;
use rand::rngs::Xoshiro256PlusPlus;

/// The deterministic generator used for everything random in the game.
pub type GameRng = Xoshiro256PlusPlus;

/// Builds the game RNG from a seed supplied by the caller.
pub fn seeded_rng(seed: u64) -> GameRng {
    GameRng::seed_from_u64(seed)
}
