use rand::RngExt;
use std::collections::HashMap;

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

#[derive(PartialEq, Eq)]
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
        damage: flat_damage, // flat damage for now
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

pub fn word_to_damage_map() -> HashMap<String, i32> {
    HashMap::from([
        ("word".to_string(), 1),
        ("dog".to_string(), 2),
        ("cat".to_string(), 3),
        ("mouse".to_string(), 4),
        ("house".to_string(), 5),
    ])
}

pub fn random_word(words_to_damage: &HashMap<String, i32>) -> String {
    let mut rng = rand::rng();
    let index = rng.random_range(0..words_to_damage.len());
    words_to_damage.keys().nth(index).unwrap().clone()

}
