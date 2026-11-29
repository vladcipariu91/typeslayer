//! Prints the replay of one bot run, for the leaderboard server's tests.
//!
//!     cargo run -p typeslayer-wasm --example bot_replay -- <seed> <wpm>
//!
//! This is a development tool. It is deliberately not part of the game binary:
//! a shipped replay generator would be a ready-made cheat.

use std::process::ExitCode;

use typeslayer_core::balance::TICK_SECONDS;
use typeslayer_core::sim::{Bot, BotProfile};
use typeslayer_core::{Game, Phase, WordBank};

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let seed = args.next().and_then(|text| text.parse::<u64>().ok());
    let wpm = args.next().and_then(|text| text.parse::<f32>().ok());
    let (Some(seed), Some(wpm)) = (seed, wpm) else {
        eprintln!("usage: bot_replay <seed> <wpm>");
        return ExitCode::from(2);
    };
    let Ok(bank) = WordBank::builtin() else {
        eprintln!("the built-in word list failed to load");
        return ExitCode::FAILURE;
    };

    let mut game = Game::new(bank, seed);
    let mut bot = Bot::new(BotProfile::new(wpm, 0.96), seed ^ 0x5eed);
    while game.phase() == Phase::Playing {
        bot.act(&mut game, TICK_SECONDS);
        game.tick();
    }
    match game.replay() {
        Some(replay) => {
            println!("{}", replay.encode());
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("the run was too long to record");
            ExitCode::FAILURE
        }
    }
}
