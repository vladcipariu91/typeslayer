use std::io::{self, BufRead};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use typeslayer_core::{
    Difficulty, Enemy, GameState, Player, RoundOutcome, WordBank, check_state, random_enemy,
    resolve_round, seeded_rng,
};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("typeslayer: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let bank = WordBank::builtin().map_err(|e| format!("built-in word list: {e}"))?;
    let seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let mut rng = seeded_rng(seed);
    let stdin = io::stdin();
    let mut lines = stdin.lock().lines();
    let mut read_input = || -> Result<Option<String>, String> {
        match lines.next() {
            None => Ok(None),
            Some(Ok(line)) => Ok(Some(line.trim().to_string())),
            Some(Err(e)) => Err(format!("could not read input: {e}")),
        }
    };

    println!("Type your name: ");
    let Some(username) = read_input()? else {
        return Ok(());
    };
    let mut player = Player {
        username,
        health: 100,
        score: 0,
    };
    let mut enemies: Vec<Enemy> = Vec::new();
    let mut game_state = GameState::Playing;

    while game_state == GameState::Playing {
        if let Some(enemy) = random_enemy(&bank, Difficulty::Easy, &mut rng) {
            println!("Enemy spawned! Type: {} to win the round", enemy.word);
            enemies.push(enemy);
        }

        println!("Your input: ");
        let Some(guessed_word) = read_input()? else {
            println!("Input closed, goodbye.");
            return Ok(());
        };

        match resolve_round(&mut player, &mut enemies, &guessed_word) {
            RoundOutcome::Hit { score, enemy } => {
                println!("You killed {}, score: {score}", enemy.word);
            }
            RoundOutcome::Miss { damage, health } => {
                println!("Wrong word: {guessed_word}. Taking {damage} damage, {health} hp left");
            }
        }
        println!(
            "{}: health {} score {}",
            player.username, player.health, player.score
        );
        game_state = check_state(&player);
    }

    match game_state {
        GameState::Won => println!("You won!"),
        GameState::Lost => println!("You lost!"),
        GameState::Playing => {}
    }
    Ok(())
}
