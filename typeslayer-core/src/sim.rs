//! A headless player, for tests and for tuning the balance.
//!
//! The bot types like a person would: it picks the most urgent enemy, pauses
//! briefly to find it, then presses keys at a fixed rate with a chance of
//! hitting the wrong one. It is pure logic, so a run is fully determined by
//! its seeds.

use rand::RngExt;

use crate::balance::TICK_SECONDS;
use crate::enemy::{Enemy, EnemyId, EnemyKind};
use crate::game::{Game, Input, Phase, Stats};
use crate::words::WordBank;
use crate::{GameRng, seeded_rng};

/// How well the bot types.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BotProfile {
    /// Keystroke rate, as words per minute at five keys per word.
    pub wpm: f32,
    /// Chance that a keystroke is the intended letter, `0.0..=1.0`.
    pub accuracy: f32,
    /// Seconds spent finding a new target before typing at it.
    pub reaction: f32,
}

impl BotProfile {
    pub fn new(wpm: f32, accuracy: f32) -> Self {
        Self {
            wpm,
            accuracy,
            reaction: 0.25,
        }
    }

    fn key_interval(&self) -> f32 {
        // Guard against zero, negative or NaN rates.
        12.0 / self.wpm.max(1.0)
    }
}

/// A simulated typist.
#[derive(Debug, Clone)]
pub struct Bot {
    profile: BotProfile,
    rng: GameRng,
    cooldown: f32,
    target: Option<EnemyId>,
}

enum Action {
    Wait(f32),
    Press(Input),
}

impl Bot {
    pub fn new(profile: BotProfile, seed: u64) -> Self {
        Self {
            profile,
            rng: seeded_rng(seed),
            cooldown: 0.0,
            target: None,
        }
    }

    /// Lets the bot act for `dt` seconds of game time. Call once per update.
    pub fn act(&mut self, game: &mut Game, dt: f32) {
        self.cooldown -= dt;
        // The cap only matters for absurd typing rates; it keeps one call
        // from spinning for long.
        for _ in 0..16 {
            if self.cooldown > 0.0 || game.phase() != Phase::Playing {
                return;
            }
            match self.decide(game) {
                None => {
                    // Nothing to type: do not bank idle time as free keys.
                    self.cooldown = 0.0;
                    self.target = None;
                    return;
                }
                Some(Action::Wait(seconds)) => self.cooldown += seconds,
                Some(Action::Press(input)) => {
                    game.handle_input(input);
                    self.cooldown += self.profile.key_interval();
                }
            }
        }
    }

    fn decide(&mut self, game: &Game) -> Option<Action> {
        let typed = game.typed();
        let hurt = game.player().hp < game.player().max_hp;
        let most_urgent = game
            .enemies()
            .iter()
            .min_by(|a, b| urgency(a, hurt).total_cmp(&urgency(b, hurt)))?;
        let current = self
            .target
            .and_then(|id| game.enemies().iter().find(|e| e.id == id));

        let target: &Enemy = match current {
            // Mid-word: stay on target.
            Some(enemy) if !typed.is_empty() && enemy.word.starts_with(typed) => enemy,
            // A slip locked onto some other word: back out of it.
            _ if !typed.is_empty() => return Some(Action::Press(Input::Backspace)),
            Some(enemy) if enemy.id == most_urgent.id => enemy,
            _ => {
                self.target = Some(most_urgent.id);
                if self.profile.reaction > 0.0 {
                    return Some(Action::Wait(self.profile.reaction));
                }
                most_urgent
            }
        };

        let wanted = target.word.chars().nth(typed.chars().count())?;
        let slip = !self
            .rng
            .random_bool(f64::from(self.profile.accuracy.clamp(0.0, 1.0)));
        let key = if slip {
            self.wrong_letter(wanted)
        } else {
            wanted
        };
        Some(Action::Press(Input::Char(key)))
    }

    fn wrong_letter(&mut self, wanted: char) -> char {
        let offset: u8 = self.rng.random_range(0..26);
        let letter = char::from(b'a' + offset);
        if letter != wanted {
            letter
        } else if letter == 'z' {
            'a'
        } else {
            char::from(b'a' + offset + 1)
        }
    }
}

/// How soon the bot wants to deal with something: lower is sooner. Enemies
/// rank by time to arrival. When hurt, a Medic is treated as more pressing
/// than its distance suggests, since it is worth more than one enemy's
/// damage; at full health it is typed only when nothing else needs attention.
fn urgency(enemy: &Enemy, hurt: bool) -> f32 {
    match (enemy.kind, hurt) {
        (EnemyKind::Medic, true) => enemy.eta() * 0.6,
        (EnemyKind::Medic, false) => enemy.eta() + 1.0e6,
        _ => enemy.eta(),
    }
}

/// How a simulated run ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunReport {
    pub seed: u64,
    /// `Playing` if the time limit ran out first.
    pub outcome: Phase,
    /// The level the run ended on.
    pub level: u32,
    pub hp: i32,
    pub stats: Stats,
}

/// Plays one whole run with a bot and reports the result.
///
/// The game is seeded with `seed`; the bot's slips use a seed derived from it.
/// The run stops after `limit_seconds` of game time if it has not ended.
pub fn simulate(bank: &WordBank, seed: u64, profile: BotProfile, limit_seconds: f32) -> RunReport {
    let mut game = Game::new(bank.clone(), seed);
    let mut bot = Bot::new(profile, seed ^ 0x9e37_79b9_7f4a_7c15);
    while game.phase() == Phase::Playing && game.stats().elapsed < limit_seconds {
        bot.act(&mut game, TICK_SECONDS);
        game.tick();
    }
    RunReport {
        seed,
        outcome: game.phase(),
        level: game.level(),
        hp: game.player().hp,
        stats: *game.stats(),
    }
}
