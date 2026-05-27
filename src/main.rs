use std::io;
mod entities;
use crate::entities::Player;
use crate::entities::Enemy;

fn main() {
    println!("Starting the game loop");

    let mut word_counter = 0;
    let mut user_input = String::new();

    loop {
        println!("your input: ");
        user_input.clear();

        io::stdin()
            .read_line(&mut user_input)
            .expect("failed to read");

        let trimmed = user_input.trim();
        if trimmed == "quit" {
            break;
        }

        word_counter += 1;

        println!("got {trimmed} and have {word_counter} words");
    }

    let player = Player {
        health: 100,
        score: 0,
    };

    println!("program exited");
}

