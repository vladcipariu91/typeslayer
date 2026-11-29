//! Typeslayer game logic. Pure data in, data out: no I/O, no clock, no
//! global randomness.

pub mod error;
pub mod words;

pub use error::{InvalidWord, WordListError};
pub use words::{Difficulty, WordBank};

use rand::rngs::Xoshiro256PlusPlus;
use rand::seq::IndexedRandom;
use rand::{Rng, SeedableRng};

/// The deterministic generator used for everything random in the game.
pub type GameRng = Xoshiro256PlusPlus;

/// Builds the game RNG from a seed supplied by the caller.
pub fn seeded_rng(seed: u64) -> GameRng {
    GameRng::seed_from_u64(seed)
}

#[derive(Debug)]
pub struct Player {
    pub username: String,
    pub health: i32,
    pub score: i32,
}

#[derive(Debug)]
pub struct Enemy {
    pub word: String,
    pub damage: i32,
}

impl Enemy {
    pub fn spawn(word: String, damage: i32) -> Self {
        Self { word, damage }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum GameState {
    Playing,
    Won,
    Lost,
}

pub enum RoundOutcome {
    Hit { score: i32, enemy: Enemy },
    Miss { damage: i32, health: i32 },
}

pub fn resolve_round(
    player: &mut Player,
    enemies: &mut Vec<Enemy>,
    guessed_word: &str,
) -> RoundOutcome {
    if let Some(index) = enemies.iter().position(|enemy| enemy.word == guessed_word) {
        let hit_enemy = enemies.remove(index);
        player.score += 1;
        return RoundOutcome::Hit {
            score: player.score,
            enemy: hit_enemy,
        };
    }

    let flat_damage = 5;
    player.health -= flat_damage;
    RoundOutcome::Miss {
        damage: flat_damage,
        health: player.health,
    }
}

pub fn check_state(player: &Player) -> GameState {
    if player.health <= 0 {
        GameState::Lost
    } else if player.score >= 3 {
        GameState::Won
    } else {
        GameState::Playing
    }
}

/// Picks a random word from one tier and derives its damage from its length.
/// Returns `None` only if the tier is empty, which a [`WordBank`] rules out.
pub fn random_enemy(bank: &WordBank, tier: Difficulty, rng: &mut impl Rng) -> Option<Enemy> {
    let word = bank.words(tier).choose(rng)?;
    let damage = i32::try_from(word.len()).unwrap_or(i32::MAX);
    Some(Enemy::spawn(word.clone(), damage))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_enemy_is_reproducible_for_a_seed() {
        let bank = WordBank::builtin().expect("built-in list");
        let pick = |seed| {
            let mut rng = seeded_rng(seed);
            random_enemy(&bank, Difficulty::Easy, &mut rng).map(|e| e.word)
        };
        assert!(pick(7).is_some());
        assert_eq!(pick(7), pick(7));
    }

    #[test]
    fn wrong_guess_costs_health_and_right_guess_scores() {
        let mut player = Player {
            username: "t".into(),
            health: 5,
            score: 0,
        };
        let mut enemies = vec![Enemy::spawn("cat".into(), 3)];
        assert!(matches!(
            resolve_round(&mut player, &mut enemies, "cat"),
            RoundOutcome::Hit { score: 1, .. }
        ));
        assert!(matches!(
            resolve_round(&mut player, &mut enemies, "cat"),
            RoundOutcome::Miss { health: 0, .. }
        ));
        assert_eq!(check_state(&player), GameState::Lost);
    }
}
