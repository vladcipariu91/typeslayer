#[derive(Debug)]
pub struct Player {
    pub health: i32,
    pub score: i32,
}

#[derive(Debug)]
pub struct Enemy {
    pub word: String,
    pub damage: i32,
}

impl Enemy {
    fn spawn() -> Self {
        // todo: use a random generator, 
        // a map between words and their cost
        Self {
            word: String::from("Highlands"),
            damage: 50,
        }
    }
}

pub enum GameState {
    Playing,
    Won,
    Lost
}