use std::io;
use typeslayer_core::{
    Enemy, GameState, Player, RoundOutcome, check_state, random_word, resolve_round,
    word_to_damage_map,
};

fn main() {
    println!("Type your name: ");
    let username = read_input();

    let mut player = Player {
        username,
        health: 100,
        score: 0,
    };

    let mut game_state = GameState::Playing;
    let words_to_damage = word_to_damage_map();
    let mut enemies: Vec<Enemy> = Vec::new();

    while game_state == GameState::Playing {
        let new_enemy_word = random_word(&words_to_damage);
        let new_enemy_word_damage = words_to_damage[&new_enemy_word];
        let enemy = Enemy::spawn(new_enemy_word, new_enemy_word_damage);
        println!("Enemy spawned! Type: {} to win the round", enemy.word);
        enemies.push(enemy);

        println!("Your input: ");
        let guessed_word = read_input();

        let round_outcome = resolve_round(&mut player, &mut enemies, &guessed_word);
        match round_outcome {
            RoundOutcome::Hit { score, enemy } => {
                println!("You got {guessed_word}, score: {score}");
                println!("You killed {}", enemy.word);
            }
            RoundOutcome::Miss { damage, health } => {
                println!("You typed the wrong word: {}", guessed_word);
                println!("Taking {} damage", damage);
                println!("You have {} hp", health);
            }
        }
        status(&player);

        game_state = check_state(&player);
    }

    match game_state {
        GameState::Playing => {}
        GameState::Won => {
            println!("You won!");
        }
        GameState::Lost => {
            println!("You lost!");
        }
    }

    println!("program exited");
}

fn status(player: &Player) {
    println!(
        "New round {}, your health: {} your score: {}",
        player.username, player.health, player.score
    );
}

fn read_input() -> String {
    let mut user_input = String::new();

    io::stdin()
        .read_line(&mut user_input)
        .expect("failed to read");

    let trimmed = user_input.trim();

    trimmed.to_string()
}
