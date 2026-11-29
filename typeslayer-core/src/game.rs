//! The real-time game: one [`Game`] is one run.
//!
//! A frontend drives it with three calls: [`Game::handle_input`] for each key,
//! [`Game::update`] with the seconds elapsed since the last frame, and
//! [`Game::drain_events`] to learn what happened. Everything else is read-only
//! state for drawing.

use std::collections::VecDeque;

use rand::RngExt;
use rand::seq::IndexedRandom;

use crate::balance::{
    BOSS_BONUS, BOSS_KNOCKBACK, BOSS_MAX_MINIONS, BOSS_MINION_INTERVAL, BOSS_MINION_SPEED,
    BOSS_SPEED, BOSS_WORDS, COMBO_CAP, COMBO_STEP, FIRST_WAVE_DELAY, INTERMISSION,
    MAX_PENDING_EVENTS, MAX_REPLAY_INPUTS, MAX_STEP, PLAYER_MAX_HP, RECENT_WORDS, RULES_VERSION,
    SPAWN_JITTER, TICK_SECONDS, TOTAL_WAVES, WAVE_BONUS, WAVE_HEAL, WORD_PICK_ATTEMPTS,
};
use crate::enemy::{Enemy, EnemyId, EnemyKind};
use crate::replay::Replay;
use crate::waves;
use crate::words::{Difficulty, WordBank};
use crate::{GameRng, seeded_rng};

/// Whether the run is still going.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Playing,
    Won,
    Lost,
}

/// A player action. Frontends translate their own key events into these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// A typed character. Only a-z (either case) has any effect.
    Char(char),
    /// Remove the last typed letter.
    Backspace,
    /// Drop everything typed so far.
    Clear,
}

/// Something that happened during `update` or `handle_input`.
#[derive(Debug, Clone, PartialEq)]
pub enum GameEvent {
    WaveStarted {
        wave: u32,
        boss: bool,
    },
    WaveCleared {
        wave: u32,
        bonus: u64,
        healed: i32,
    },
    EnemySpawned {
        id: EnemyId,
        kind: EnemyKind,
    },
    EnemyKilled {
        id: EnemyId,
        kind: EnemyKind,
        lane: f32,
        distance: f32,
        points: u64,
    },
    /// The boss lost a word but is still alive.
    BossDamaged {
        words_left: u32,
        points: u64,
    },
    /// An enemy reached the player.
    PlayerHit {
        kind: EnemyKind,
        damage: i32,
        lane: f32,
    },
    /// A letter was typed that matches no enemy.
    Mistake {
        typed: char,
    },
    Won,
    Lost,
}

/// The player's health.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Player {
    pub hp: i32,
    pub max_hp: i32,
}

/// Running totals for a run.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stats {
    pub score: u64,
    /// Kills in a row without a mistake or taking a hit.
    pub combo: u32,
    pub max_combo: u32,
    pub kills: u32,
    /// Letter keys pressed while enemies were on the field.
    pub keystrokes: u32,
    /// Of those, how many extended a matching word.
    pub correct_keystrokes: u32,
    pub damage_taken: i32,
    pub waves_cleared: u32,
    /// Seconds of play, excluding anything the frontend did not pass to
    /// `update` (pauses, menus).
    pub elapsed: f32,
    /// Seconds during which at least one enemy was on the field. WPM is
    /// measured against this so intermissions do not drag it down.
    pub active_time: f32,
}

impl Stats {
    /// Words per minute, counting five correct keystrokes as a word.
    pub fn wpm(&self) -> f32 {
        if self.active_time < 1.0 {
            return 0.0;
        }
        (self.correct_keystrokes as f32 / 5.0) / (self.active_time / 60.0)
    }

    /// Share of keystrokes that were correct, `0.0..=1.0`. `1.0` before any
    /// key has been pressed.
    pub fn accuracy(&self) -> f32 {
        if self.keystrokes == 0 {
            1.0
        } else {
            self.correct_keystrokes as f32 / self.keystrokes as f32
        }
    }

    /// The score multiplier the current combo gives.
    pub fn combo_multiplier(&self) -> f32 {
        1.0 + self.combo.min(COMBO_CAP) as f32 * COMBO_STEP
    }
}

/// Where the run is in its wave sequence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaveInfo {
    /// 1-based number of the current wave, or of the upcoming one during an
    /// intermission.
    pub number: u32,
    pub total: u32,
    pub boss: bool,
    /// Seconds until the wave starts, while between waves.
    pub intermission: Option<f32>,
    /// Enemies this wave has yet to spawn.
    pub remaining_spawns: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum WaveState {
    Intermission { remaining: f32 },
    Active { to_spawn: u32, spawn_timer: f32 },
}

/// One run of the game.
#[derive(Debug, Clone)]
pub struct Game {
    rng: GameRng,
    seed: u64,
    bank: WordBank,
    player: Player,
    enemies: Vec<Enemy>,
    next_id: u32,
    typed: String,
    wave: u32,
    wave_state: WaveState,
    stats: Stats,
    phase: Phase,
    events: Vec<GameEvent>,
    recent_words: VecDeque<String>,
    /// Fixed steps simulated so far.
    ticks: u32,
    /// Real time handed to `update` that has not yet filled a whole tick.
    accumulator: f32,
    /// Every input that had an effect, with the tick it arrived on.
    recorded: Vec<(u32, Input)>,
    /// False once `recorded` hit its cap and stopped being a full record.
    recording_complete: bool,
}

impl Game {
    /// Starts a run. The same bank and seed, fed the same inputs and time
    /// steps, always produce the same run.
    pub fn new(bank: WordBank, seed: u64) -> Self {
        Self {
            rng: seeded_rng(seed),
            seed,
            bank,
            player: Player {
                hp: PLAYER_MAX_HP,
                max_hp: PLAYER_MAX_HP,
            },
            enemies: Vec::new(),
            next_id: 0,
            typed: String::new(),
            wave: 1,
            wave_state: WaveState::Intermission {
                remaining: FIRST_WAVE_DELAY,
            },
            stats: Stats::default(),
            phase: Phase::Playing,
            events: Vec::new(),
            recent_words: VecDeque::new(),
            ticks: 0,
            accumulator: 0.0,
            recorded: Vec::new(),
            recording_complete: true,
        }
    }

    // ----- read-only state -------------------------------------------------

    pub fn phase(&self) -> Phase {
        self.phase
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn player(&self) -> Player {
        self.player
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    /// Enemies on the field, oldest first.
    pub fn enemies(&self) -> &[Enemy] {
        &self.enemies
    }

    /// The letters typed so far. Always a prefix of at least one enemy's word,
    /// or empty.
    pub fn typed(&self) -> &str {
        &self.typed
    }

    pub fn wave(&self) -> WaveInfo {
        let (intermission, remaining_spawns) = match self.wave_state {
            WaveState::Intermission { remaining } => (Some(remaining.max(0.0)), 0),
            WaveState::Active { to_spawn, .. } => (None, to_spawn),
        };
        WaveInfo {
            number: self.wave,
            total: TOTAL_WAVES,
            boss: waves::is_boss_wave(self.wave),
            intermission,
            remaining_spawns,
        }
    }

    /// Takes every event recorded since the last call.
    pub fn drain_events(&mut self) -> Vec<GameEvent> {
        std::mem::take(&mut self.events)
    }

    // ----- driving the game -----------------------------------------------

    /// Advances the run by `dt` seconds of real time. Negative, NaN or
    /// infinite values are ignored and long steps are clamped to [`MAX_STEP`].
    ///
    /// The game itself only ever moves in whole ticks of [`TICK_SECONDS`];
    /// this banks `dt` and runs as many ticks as it covers, so the frame rate
    /// of the caller never changes how a run plays out.
    pub fn update(&mut self, dt: f32) {
        if self.phase != Phase::Playing || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.accumulator += dt.min(MAX_STEP);
        while self.accumulator >= TICK_SECONDS && self.phase == Phase::Playing {
            self.accumulator -= TICK_SECONDS;
            self.tick();
        }
    }

    /// Advances the run by exactly one tick. Does nothing once it is over.
    pub fn tick(&mut self) {
        if self.phase != Phase::Playing {
            return;
        }
        let dt = TICK_SECONDS;
        self.ticks = self.ticks.saturating_add(1);

        self.stats.elapsed += dt;
        if !self.enemies.is_empty() {
            self.stats.active_time += dt;
        }

        self.step_wave(dt);
        self.step_enemies(dt);
        self.resolve_arrivals();
        self.prune_typed();

        if self.player.hp <= 0 {
            self.player.hp = 0;
            self.phase = Phase::Lost;
            self.typed.clear();
            self.push_event(GameEvent::Lost);
            return;
        }
        self.finish_wave_if_clear();
    }

    /// Applies one player action. Ignored once the run is over.
    ///
    /// Inputs that change nothing (a symbol, a letter with no enemy on the
    /// field, Backspace on an empty buffer) are dropped here and never
    /// recorded, so a replay holds only what mattered.
    pub fn handle_input(&mut self, input: Input) {
        if self.phase != Phase::Playing {
            return;
        }
        let input = match input {
            Input::Backspace | Input::Clear if self.typed.is_empty() => return,
            Input::Char(c) if !c.is_ascii_alphabetic() || self.enemies.is_empty() => return,
            Input::Char(c) => Input::Char(c.to_ascii_lowercase()),
            other => other,
        };
        if self.recorded.len() < MAX_REPLAY_INPUTS {
            self.recorded.push((self.ticks, input));
        } else {
            self.recording_complete = false;
        }
        match input {
            Input::Backspace => {
                self.typed.pop();
            }
            Input::Clear => self.typed.clear(),
            Input::Char(c) => self.type_char(c),
        }
    }

    /// Number of ticks simulated so far.
    pub fn ticks(&self) -> u32 {
        self.ticks
    }

    /// Everything needed to re-run this game exactly: its seed, how long it
    /// has run, and each input with its tick. `None` if the run was so long
    /// that the record had to be cut off.
    pub fn replay(&self) -> Option<Replay> {
        self.recording_complete.then(|| Replay {
            rules_version: RULES_VERSION,
            seed: self.seed,
            ticks: self.ticks,
            inputs: self.recorded.clone(),
        })
    }

    // ----- typing ----------------------------------------------------------

    /// `c` is a lower-case letter and at least one enemy is out; both are
    /// checked by `handle_input`.
    fn type_char(&mut self, c: char) {
        self.stats.keystrokes += 1;

        self.typed.push(c);
        let matches_any = self
            .enemies
            .iter()
            .any(|e| e.word.starts_with(self.typed.as_str()));
        if !matches_any {
            self.typed.pop();
            self.stats.combo = 0;
            self.push_event(GameEvent::Mistake { typed: c });
            return;
        }
        self.stats.correct_keystrokes += 1;

        // A completed word hits the closest enemy carrying it.
        let target = self
            .enemies
            .iter()
            .filter(|e| e.word == self.typed)
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
            .map(|e| e.id);
        if let Some(id) = target {
            self.typed.clear();
            self.strike(id);
        }
    }

    fn strike(&mut self, id: EnemyId) {
        let Some(index) = self.enemies.iter().position(|e| e.id == id) else {
            return;
        };
        let Some(enemy) = self.enemies.get(index) else {
            return;
        };
        let kind = enemy.kind;
        let letters = enemy.word.len() as u64;
        let survives = enemy.words_left > 1;

        self.stats.combo += 1;
        self.stats.max_combo = self.stats.max_combo.max(self.stats.combo);
        let combo = u64::from(self.stats.combo.min(COMBO_CAP));
        // Integer form of `letters * per_letter * (1 + combo * COMBO_STEP)`.
        let points = letters * kind.score_per_letter() * (20 + combo) / 20;
        self.stats.score += points;

        if survives {
            self.damage_boss(index, points);
        } else {
            self.kill(index, points);
        }
    }

    /// Takes one word off a multi-word enemy and gives it the next one.
    fn damage_boss(&mut self, index: usize, points: u64) {
        let next_word = self.pick_word(Difficulty::Hard);
        let Some(boss) = self.enemies.get_mut(index) else {
            return;
        };
        match next_word {
            Some(word) => {
                boss.words_left -= 1;
                boss.distance = (boss.distance + BOSS_KNOCKBACK).min(1.0);
                boss.word = word.clone();
                let words_left = boss.words_left;
                self.remember(word);
                self.push_event(GameEvent::BossDamaged { words_left, points });
            }
            // Unreachable with a valid bank; ending the fight beats stalling.
            None => self.kill(index, points),
        }
    }

    fn kill(&mut self, index: usize, points: u64) {
        if index >= self.enemies.len() {
            return;
        }
        let enemy = self.enemies.remove(index);
        self.stats.kills += 1;
        self.push_event(GameEvent::EnemyKilled {
            id: enemy.id,
            kind: enemy.kind,
            lane: enemy.lane,
            distance: enemy.distance,
            points,
        });

        match enemy.kind {
            EnemyKind::Splitter => {
                let distance = (enemy.distance + 0.08).min(1.0);
                for offset in [-0.12, 0.12] {
                    let lane = (enemy.lane + offset).clamp(0.0, 1.0);
                    self.spawn(EnemyKind::Shard, lane, distance, enemy.speed);
                }
            }
            EnemyKind::Boss => {
                self.stats.score += BOSS_BONUS;
                self.stats.waves_cleared += 1;
                self.enemies.clear();
                self.typed.clear();
                self.phase = Phase::Won;
                self.push_event(GameEvent::Won);
            }
            _ => {}
        }
    }

    /// Drops the typed prefix if the enemy it was aimed at is gone.
    fn prune_typed(&mut self) {
        if self.typed.is_empty() {
            return;
        }
        let still_valid = self
            .enemies
            .iter()
            .any(|e| e.word.starts_with(self.typed.as_str()));
        if !still_valid {
            self.typed.clear();
        }
    }

    // ----- waves and spawning ---------------------------------------------

    fn step_wave(&mut self, dt: f32) {
        match self.wave_state {
            WaveState::Intermission { remaining } => {
                let remaining = remaining - dt;
                if remaining <= 0.0 {
                    self.start_wave();
                } else {
                    self.wave_state = WaveState::Intermission { remaining };
                }
            }
            WaveState::Active {
                to_spawn,
                spawn_timer,
            } => {
                if to_spawn == 0 {
                    return;
                }
                let mut to_spawn = to_spawn;
                let mut spawn_timer = spawn_timer - dt;
                if spawn_timer <= 0.0 {
                    let kind = waves::pick_kind(self.wave, &mut self.rng);
                    let lane = self.pick_lane();
                    let speed = waves::plan(self.wave).base_speed;
                    // A failed spawn still counts, so a wave can never stall.
                    self.spawn(kind, lane, 1.0, speed);
                    to_spawn -= 1;
                    let (low, high) = SPAWN_JITTER;
                    let jitter = self.rng.random_range(low..high);
                    spawn_timer += waves::plan(self.wave).spawn_interval * jitter;
                }
                self.wave_state = WaveState::Active {
                    to_spawn,
                    spawn_timer,
                };
            }
        }
    }

    fn start_wave(&mut self) {
        let boss = waves::is_boss_wave(self.wave);
        self.push_event(GameEvent::WaveStarted {
            wave: self.wave,
            boss,
        });
        if boss {
            self.wave_state = WaveState::Active {
                to_spawn: 0,
                spawn_timer: 0.0,
            };
            if self.spawn(EnemyKind::Boss, 0.5, 1.0, BOSS_SPEED).is_none() {
                // Unreachable with a valid bank; never leave a run unwinnable.
                self.phase = Phase::Won;
                self.push_event(GameEvent::Won);
            }
        } else {
            self.wave_state = WaveState::Active {
                to_spawn: waves::plan(self.wave).count,
                spawn_timer: 0.0,
            };
        }
    }

    fn finish_wave_if_clear(&mut self) {
        let spawning_done = matches!(self.wave_state, WaveState::Active { to_spawn: 0, .. });
        if !spawning_done || !self.enemies.is_empty() || waves::is_boss_wave(self.wave) {
            return;
        }
        let bonus = u64::from(self.wave) * WAVE_BONUS;
        let healed = WAVE_HEAL.min(self.player.max_hp - self.player.hp).max(0);
        self.player.hp += healed;
        self.stats.score += bonus;
        self.stats.waves_cleared += 1;
        self.push_event(GameEvent::WaveCleared {
            wave: self.wave,
            bonus,
            healed,
        });
        self.wave += 1;
        self.wave_state = WaveState::Intermission {
            remaining: INTERMISSION,
        };
    }

    fn step_enemies(&mut self, dt: f32) {
        let minions = self
            .enemies
            .iter()
            .filter(|e| e.kind != EnemyKind::Boss)
            .count();
        let mut summon = false;
        for enemy in &mut self.enemies {
            enemy.advance(dt);
            if enemy.kind == EnemyKind::Boss {
                enemy.minion_timer -= dt;
                if enemy.minion_timer <= 0.0 {
                    enemy.minion_timer += BOSS_MINION_INTERVAL;
                    summon = minions < BOSS_MAX_MINIONS;
                }
            }
        }
        if summon {
            let kind = if self.rng.random_bool(0.5) {
                EnemyKind::Runner
            } else {
                EnemyKind::Grunt
            };
            let lane = self.pick_lane();
            let speed = waves::plan(self.wave).base_speed * BOSS_MINION_SPEED;
            self.spawn(kind, lane, 1.0, speed);
        }
    }

    fn resolve_arrivals(&mut self) {
        if !self.enemies.iter().any(Enemy::has_arrived) {
            return;
        }
        let (arrived, alive): (Vec<Enemy>, Vec<Enemy>) = std::mem::take(&mut self.enemies)
            .into_iter()
            .partition(Enemy::has_arrived);
        self.enemies = alive;
        for enemy in arrived {
            let damage = if enemy.kind == EnemyKind::Boss {
                self.player.hp.max(enemy.kind.damage())
            } else {
                enemy.kind.damage()
            };
            self.player.hp -= damage;
            self.stats.damage_taken += damage;
            self.stats.combo = 0;
            self.push_event(GameEvent::PlayerHit {
                kind: enemy.kind,
                damage,
                lane: enemy.lane,
            });
        }
    }

    /// Adds an enemy with a freshly picked word. Returns `None` only if no
    /// word could be found, which a valid [`WordBank`] rules out.
    fn spawn(&mut self, kind: EnemyKind, lane: f32, distance: f32, speed: f32) -> Option<EnemyId> {
        let tier = waves::word_tier(kind, self.wave, &mut self.rng);
        let word = self.pick_word(tier)?;
        let id = EnemyId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1);
        self.remember(word.clone());
        self.enemies.push(Enemy {
            id,
            kind,
            word,
            lane: lane.clamp(0.0, 1.0),
            distance,
            words_left: if kind == EnemyKind::Boss {
                BOSS_WORDS.max(1)
            } else {
                1
            },
            speed,
            age: 0.0,
            minion_timer: BOSS_MINION_INTERVAL,
        });
        self.push_event(GameEvent::EnemySpawned { id, kind });
        Some(id)
    }

    /// Chooses a word that can be typed unambiguously.
    ///
    /// Preference order: a word whose first letter no live enemy uses and that
    /// was not seen recently; then any word that is not a prefix of (or
    /// prefixed by) a live word; then, for tiny custom lists, anything at all.
    fn pick_word(&mut self, tier: Difficulty) -> Option<String> {
        let words = self.bank.words(tier);
        let mut fallback: Option<&String> = None;
        for attempt in 0..WORD_PICK_ATTEMPTS {
            let candidate = words.choose(&mut self.rng)?;
            let clashes = self
                .enemies
                .iter()
                .any(|e| e.word.starts_with(candidate.as_str()) || candidate.starts_with(&e.word));
            if clashes {
                continue;
            }
            if fallback.is_none() {
                fallback = Some(candidate);
            }
            if self.recent_words.contains(candidate) {
                continue;
            }
            let first = candidate.chars().next();
            let letter_free = !self.enemies.iter().any(|e| e.word.chars().next() == first);
            if letter_free || attempt >= WORD_PICK_ATTEMPTS / 2 {
                return Some(candidate.clone());
            }
        }
        match fallback {
            Some(word) => Some(word.clone()),
            None => words.choose(&mut self.rng).cloned(),
        }
    }

    fn remember(&mut self, word: String) {
        self.recent_words.push_back(word);
        while self.recent_words.len() > RECENT_WORDS {
            self.recent_words.pop_front();
        }
    }

    /// Picks a lane away from enemies that have only just spawned, so words
    /// do not land on top of each other.
    fn pick_lane(&mut self) -> f32 {
        let mut best = 0.5;
        let mut best_gap = -1.0;
        for _ in 0..4 {
            let lane: f32 = self.rng.random_range(0.0..1.0);
            let gap = self
                .enemies
                .iter()
                .filter(|e| e.distance > 0.7)
                .map(|e| (e.lane - lane).abs())
                .fold(1.0, f32::min);
            if gap > best_gap {
                best = lane;
                best_gap = gap;
            }
        }
        best
    }

    fn push_event(&mut self, event: GameEvent) {
        if self.events.len() >= MAX_PENDING_EVENTS {
            self.events.remove(0);
        }
        self.events.push(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bank() -> WordBank {
        WordBank::builtin().expect("built-in word list")
    }

    /// A game whose wave spawner stays out of the way.
    fn quiet_game() -> Game {
        let mut game = Game::new(bank(), 1);
        game.wave_state = WaveState::Intermission { remaining: 1.0e9 };
        game
    }

    fn put(game: &mut Game, kind: EnemyKind, word: &str, distance: f32) -> EnemyId {
        let id = EnemyId(game.next_id);
        game.next_id += 1;
        game.enemies.push(Enemy {
            id,
            kind,
            word: word.to_string(),
            lane: 0.5,
            distance,
            words_left: if kind == EnemyKind::Boss {
                BOSS_WORDS
            } else {
                1
            },
            speed: 0.1,
            age: 0.0,
            minion_timer: BOSS_MINION_INTERVAL,
        });
        id
    }

    fn type_str(game: &mut Game, text: &str) {
        for c in text.chars() {
            game.handle_input(Input::Char(c));
        }
    }

    fn run(game: &mut Game, seconds: f32) {
        let ticks = (seconds / TICK_SECONDS).round() as u32;
        for _ in 0..ticks {
            game.tick();
        }
    }

    #[test]
    fn new_game_waits_for_the_first_wave() {
        let game = Game::new(bank(), 42);
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.seed(), 42);
        assert_eq!(game.player().hp, PLAYER_MAX_HP);
        assert!(game.enemies().is_empty());
        assert_eq!(game.typed(), "");
        let wave = game.wave();
        assert_eq!(
            (wave.number, wave.total, wave.boss),
            (1, TOTAL_WAVES, false)
        );
        assert_eq!(wave.intermission, Some(FIRST_WAVE_DELAY));
    }

    #[test]
    fn first_wave_starts_and_spawns_after_the_delay() {
        let mut game = Game::new(bank(), 42);
        run(&mut game, FIRST_WAVE_DELAY - 0.2);
        assert!(game.enemies().is_empty());
        run(&mut game, 0.5);
        assert_eq!(game.enemies().len(), 1);
        let events = game.drain_events();
        assert!(events.contains(&GameEvent::WaveStarted {
            wave: 1,
            boss: false
        }));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, GameEvent::EnemySpawned { .. }))
        );
        assert!(game.drain_events().is_empty());
        let wave = game.wave();
        assert_eq!(wave.intermission, None);
        assert_eq!(wave.remaining_spawns, waves::plan(1).count - 1);
        let enemy = &game.enemies()[0];
        assert_eq!(enemy.kind, EnemyKind::Grunt);
        assert!(enemy.distance > 0.9 && enemy.eta().is_finite());
    }

    #[test]
    fn correct_letters_build_a_prefix_and_wrong_ones_are_rejected() {
        let mut game = quiet_game();
        put(&mut game, EnemyKind::Grunt, "house", 0.8);
        put(&mut game, EnemyKind::Grunt, "cat", 0.8);
        game.stats.combo = 3;

        type_str(&mut game, "ho");
        assert_eq!(game.typed(), "ho");
        assert_eq!(game.stats().combo, 3);

        game.handle_input(Input::Char('x'));
        assert_eq!(
            game.typed(),
            "ho",
            "a wrong letter must not enter the buffer"
        );
        assert_eq!(game.stats().combo, 0);
        assert_eq!(game.stats().keystrokes, 3);
        assert_eq!(game.stats().correct_keystrokes, 2);
        assert!(
            game.drain_events()
                .contains(&GameEvent::Mistake { typed: 'x' })
        );

        // 'c' starts "cat" but "hoc" matches nothing.
        game.handle_input(Input::Char('c'));
        assert_eq!(game.typed(), "ho");
    }

    #[test]
    fn completing_a_word_kills_scores_and_builds_combo() {
        let mut game = quiet_game();
        let id = put(&mut game, EnemyKind::Grunt, "cat", 0.6);
        put(&mut game, EnemyKind::Runner, "dog", 0.9);

        type_str(&mut game, "cat");
        assert_eq!(game.typed(), "");
        assert_eq!(game.enemies().len(), 1);
        assert_eq!(game.stats().kills, 1);
        assert_eq!(game.stats().combo, 1);
        // 3 letters * 10 per letter * 1.05 combo multiplier.
        assert_eq!(game.stats().score, 31);
        assert!(game.drain_events().iter().any(|e| matches!(
            e,
            GameEvent::EnemyKilled { id: killed, kind: EnemyKind::Grunt, points: 31, .. } if *killed == id
        )));

        type_str(&mut game, "dog");
        assert_eq!(game.stats().combo, 2);
        assert_eq!(game.stats().max_combo, 2);
        // 3 letters * 14 per letter * 1.10.
        assert_eq!(game.stats().score, 31 + 46);
    }

    #[test]
    fn combo_multiplier_is_capped() {
        let mut stats = Stats::default();
        assert_eq!(stats.combo_multiplier(), 1.0);
        stats.combo = COMBO_CAP * 5;
        assert_eq!(
            stats.combo_multiplier(),
            1.0 + COMBO_CAP as f32 * COMBO_STEP
        );

        let mut game = quiet_game();
        game.stats.combo = 1000;
        put(&mut game, EnemyKind::Grunt, "cat", 0.5);
        type_str(&mut game, "cat");
        assert_eq!(
            game.stats().score,
            3 * 10 * (20 + u64::from(COMBO_CAP)) / 20
        );
    }

    #[test]
    fn backspace_and_clear_edit_the_buffer() {
        let mut game = quiet_game();
        put(&mut game, EnemyKind::Grunt, "house", 0.8);
        type_str(&mut game, "hou");
        game.handle_input(Input::Backspace);
        assert_eq!(game.typed(), "ho");
        game.handle_input(Input::Clear);
        assert_eq!(game.typed(), "");
        game.handle_input(Input::Backspace);
        assert_eq!(game.typed(), "");
        // Editing keys are not typing: they do not touch accuracy.
        assert_eq!(game.stats().keystrokes, 3);
    }

    #[test]
    fn case_is_folded_and_non_letters_are_ignored() {
        let mut game = quiet_game();
        put(&mut game, EnemyKind::Grunt, "cat", 0.8);
        for c in [' ', '1', '-', '\n', 'é', '\u{1f600}', '\0'] {
            game.handle_input(Input::Char(c));
        }
        assert_eq!(game.stats().keystrokes, 0);
        type_str(&mut game, "CaT");
        assert_eq!(game.stats().kills, 1);
    }

    #[test]
    fn typing_at_an_empty_field_costs_nothing() {
        let mut game = quiet_game();
        type_str(&mut game, "hello");
        assert_eq!(game.typed(), "");
        assert_eq!(game.stats().keystrokes, 0);
        assert_eq!(game.stats().accuracy(), 1.0);
        assert!(game.drain_events().is_empty());
    }

    #[test]
    fn duplicate_words_hit_the_closest_enemy() {
        let mut game = quiet_game();
        let far = put(&mut game, EnemyKind::Grunt, "cat", 0.9);
        let near = put(&mut game, EnemyKind::Grunt, "cat", 0.2);
        type_str(&mut game, "cat");
        assert_eq!(game.enemies().len(), 1);
        assert_eq!(game.enemies()[0].id, far);
        assert_ne!(game.enemies()[0].id, near);
    }

    #[test]
    fn an_arriving_enemy_hurts_and_breaks_the_combo() {
        let mut game = quiet_game();
        put(&mut game, EnemyKind::Brute, "elephant", 0.001);
        put(&mut game, EnemyKind::Grunt, "cat", 0.9);
        game.stats.combo = 7;
        type_str(&mut game, "ele");

        game.update(0.05);
        assert_eq!(game.player().hp, PLAYER_MAX_HP - EnemyKind::Brute.damage());
        assert_eq!(game.stats().damage_taken, EnemyKind::Brute.damage());
        assert_eq!(game.stats().combo, 0);
        assert_eq!(game.enemies().len(), 1);
        assert_eq!(
            game.typed(),
            "",
            "the prefix aimed at a gone enemy is dropped"
        );
        assert!(game.drain_events().iter().any(|e| matches!(
            e,
            GameEvent::PlayerHit {
                kind: EnemyKind::Brute,
                damage: 20,
                ..
            }
        )));
    }

    #[test]
    fn running_out_of_health_ends_the_run_for_good() {
        let mut game = quiet_game();
        game.player.hp = 5;
        put(&mut game, EnemyKind::Grunt, "cat", 0.001);
        put(&mut game, EnemyKind::Grunt, "dog", 0.9);
        game.update(0.05);
        assert_eq!(game.phase(), Phase::Lost);
        assert_eq!(game.player().hp, 0);
        assert_eq!(game.drain_events().last(), Some(&GameEvent::Lost));

        let before = (game.stats, game.enemies.clone());
        type_str(&mut game, "dog");
        game.update(0.05);
        assert_eq!((game.stats, game.enemies.clone()), before);
        assert!(game.drain_events().is_empty());
    }

    #[test]
    fn bad_time_steps_are_ignored_and_long_ones_clamped() {
        let mut game = quiet_game();
        put(&mut game, EnemyKind::Grunt, "cat", 0.9);
        for dt in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 0.0] {
            game.update(dt);
        }
        assert_eq!(game.stats().elapsed, 0.0);
        assert_eq!(game.enemies()[0].distance, 0.9);

        game.update(60.0);
        let elapsed = game.stats().elapsed;
        assert!(
            elapsed > MAX_STEP - 2.0 * TICK_SECONDS && elapsed <= MAX_STEP + 1e-6,
            "{elapsed}"
        );
        assert_eq!(game.ticks(), (elapsed / TICK_SECONDS).round() as u32);
        assert!(game.enemies()[0].distance > 0.88);
    }

    #[test]
    fn a_splitter_leaves_two_shards() {
        let mut game = quiet_game();
        put(&mut game, EnemyKind::Splitter, "garden", 0.5);
        type_str(&mut game, "garden");
        let shards: Vec<_> = game.enemies().iter().collect();
        assert_eq!(shards.len(), 2);
        assert!(shards.iter().all(|e| e.kind == EnemyKind::Shard));
        assert!(shards.iter().all(|e| e.distance > 0.5));
        assert!(shards[0].lane < 0.5 && shards[1].lane > 0.5);
        assert_ne!(shards[0].word, shards[1].word);
        assert_eq!(game.stats().kills, 1);
    }

    #[test]
    fn kinds_move_differently() {
        let travelled = |kind, seconds| {
            let mut game = quiet_game();
            put(&mut game, kind, "zzzz", 1.0);
            run(&mut game, seconds);
            1.0 - game.enemies()[0].distance
        };
        let grunt = travelled(EnemyKind::Grunt, 1.0);
        assert!(travelled(EnemyKind::Runner, 1.0) > grunt * 1.5);
        assert!(travelled(EnemyKind::Brute, 1.0) < grunt * 0.7);

        // A Lurker creeps, then lunges.
        let creep = travelled(EnemyKind::Lurker, 1.4);
        let with_lunge = travelled(EnemyKind::Lurker, 2.4);
        assert!(creep < grunt * 0.4, "creep {creep} vs grunt {grunt}");
        assert!(with_lunge - creep > grunt * 1.5);
        for kind in EnemyKind::ALL {
            assert!(kind.mean_speed_factor() > 0.0, "{}", kind.name());
            assert!(kind.damage() > 0 && kind.score_per_letter() > 0);
        }
    }

    #[test]
    fn the_boss_takes_every_word_and_then_the_run_is_won() {
        let mut game = quiet_game();
        game.wave = TOTAL_WAVES;
        game.wave_state = WaveState::Intermission { remaining: 0.01 };
        game.update(0.05);
        assert!(game.wave().boss);
        assert!(game.drain_events().contains(&GameEvent::WaveStarted {
            wave: TOTAL_WAVES,
            boss: true
        }));
        assert_eq!(game.enemies().len(), 1);
        assert_eq!(game.enemies()[0].kind, EnemyKind::Boss);
        assert_eq!(game.enemies()[0].words_left, BOSS_WORDS);

        game.enemies[0].distance = 0.5;
        let first = game.enemies()[0].word.clone();
        type_str(&mut game, &first);
        let boss = &game.enemies()[0];
        assert_eq!(boss.words_left, BOSS_WORDS - 1);
        assert_ne!(boss.word, first);
        assert!((boss.distance - (0.5 + BOSS_KNOCKBACK)).abs() < 1e-6);
        assert_eq!(game.stats().kills, 0);
        assert!(game.drain_events().iter().any(
            |e| matches!(e, GameEvent::BossDamaged { words_left, .. } if *words_left == BOSS_WORDS - 1)
        ));

        for _ in 1..BOSS_WORDS {
            assert_eq!(game.phase(), Phase::Playing);
            let word = game.enemies()[0].word.clone();
            type_str(&mut game, &word);
        }
        assert_eq!(game.phase(), Phase::Won);
        assert!(game.enemies().is_empty());
        assert!(game.stats().score > BOSS_BONUS);
        assert_eq!(game.drain_events().last(), Some(&GameEvent::Won));
    }

    #[test]
    fn the_boss_summons_a_limited_number_of_minions() {
        let mut game = quiet_game();
        game.wave = TOTAL_WAVES;
        game.wave_state = WaveState::Active {
            to_spawn: 0,
            spawn_timer: 0.0,
        };
        put(&mut game, EnemyKind::Boss, "labyrinth", 1.0);
        game.enemies[0].speed = 0.0;
        // Freeze minions in place so none arrive during the test.
        for _ in 0..(BOSS_MINION_INTERVAL as u32 * 12) {
            run(&mut game, 1.0);
            for enemy in &mut game.enemies {
                enemy.distance = 1.0;
            }
        }
        let minions = game
            .enemies()
            .iter()
            .filter(|e| e.kind != EnemyKind::Boss)
            .count();
        assert_eq!(minions, BOSS_MAX_MINIONS);
        assert_eq!(game.phase(), Phase::Playing);
    }

    #[test]
    fn the_boss_arriving_is_fatal_at_any_health() {
        let mut game = quiet_game();
        game.player.max_hp = 500;
        game.player.hp = 500;
        put(&mut game, EnemyKind::Boss, "labyrinth", 0.0001);
        game.update(0.05);
        assert_eq!(game.phase(), Phase::Lost);
        assert_eq!(game.player().hp, 0);
    }

    #[test]
    fn clearing_a_wave_heals_pays_and_queues_the_next() {
        let mut game = quiet_game();
        game.player.hp = 95;
        game.wave = 3;
        game.wave_state = WaveState::Active {
            to_spawn: 0,
            spawn_timer: 0.0,
        };
        put(&mut game, EnemyKind::Grunt, "cat", 0.5);
        game.update(0.05);
        assert_eq!(game.wave().number, 3, "not clear while an enemy lives");

        type_str(&mut game, "cat");
        let score = game.stats().score;
        game.update(0.05);
        assert_eq!(game.player().hp, PLAYER_MAX_HP, "healing stops at max");
        assert_eq!(game.stats().score, score + 3 * WAVE_BONUS);
        assert_eq!(game.stats().waves_cleared, 1);
        let wave = game.wave();
        assert_eq!(wave.number, 4);
        assert!(wave.intermission.is_some());
        assert!(game.drain_events().contains(&GameEvent::WaveCleared {
            wave: 3,
            bonus: 3 * WAVE_BONUS,
            healed: 5
        }));
    }

    #[test]
    fn stats_report_wpm_and_accuracy() {
        let stats = Stats {
            keystrokes: 100,
            correct_keystrokes: 90,
            active_time: 30.0,
            ..Stats::default()
        };
        assert!((stats.accuracy() - 0.9).abs() < 1e-6);
        // 90 keys = 18 words in half a minute.
        assert!((stats.wpm() - 36.0).abs() < 1e-3);
        assert_eq!(Stats::default().wpm(), 0.0);
        assert_eq!(Stats::default().accuracy(), 1.0);
    }

    #[test]
    fn only_time_with_enemies_counts_towards_wpm() {
        let mut game = quiet_game();
        run(&mut game, 1.0);
        assert_eq!(game.stats().active_time, 0.0);
        put(&mut game, EnemyKind::Grunt, "cat", 0.9);
        run(&mut game, 1.0);
        assert!((game.stats().active_time - 1.0).abs() < 1e-3);
        assert!((game.stats().elapsed - 2.0).abs() < 1e-3);
    }

    #[test]
    fn undrained_events_are_capped() {
        let mut game = quiet_game();
        put(&mut game, EnemyKind::Grunt, "cat", 0.9);
        for _ in 0..(MAX_PENDING_EVENTS * 2) {
            game.handle_input(Input::Char('x'));
        }
        assert_eq!(game.drain_events().len(), MAX_PENDING_EVENTS);
    }

    #[test]
    fn live_words_never_shadow_each_other() {
        let mut game = Game::new(bank(), 99);
        game.player.max_hp = i32::MAX;
        game.player.hp = i32::MAX;
        for _ in 0..(120 * 20) {
            game.update(0.05);
            let words: Vec<&str> = game.enemies().iter().map(|e| e.word.as_str()).collect();
            for (i, a) in words.iter().enumerate() {
                for b in words.iter().skip(i + 1) {
                    assert!(
                        !a.starts_with(b) && !b.starts_with(a),
                        "{a} and {b} are ambiguous"
                    );
                }
            }
        }
        assert!(game.wave().number >= 4, "the run should have progressed");
    }

    #[test]
    fn same_seed_and_inputs_give_the_same_run() {
        let play = |seed| {
            let mut game = Game::new(bank(), seed);
            for step in 0..2000u32 {
                game.update(1.0 / 30.0);
                if step % 3 == 0 {
                    let next = game
                        .enemies()
                        .first()
                        .and_then(|e| e.word.chars().nth(game.typed().chars().count()));
                    if let Some(c) = next {
                        game.handle_input(Input::Char(c));
                    }
                }
            }
            (*game.stats(), game.enemies().to_vec(), game.player())
        };
        assert_eq!(play(7), play(7));
        assert_ne!(play(7), play(8));
    }

    #[test]
    fn a_tiny_word_list_neither_panics_nor_stalls() {
        let tiny = WordBank::parse("[easy]\nab\n[medium]\nabc\n[hard]\nabcd\n").expect("valid");
        let mut game = Game::new(tiny, 5);
        game.player.max_hp = i32::MAX;
        game.player.hp = i32::MAX;
        let mut steps = 0u32;
        while game.phase() == Phase::Playing && steps < 400_000 {
            game.update(0.05);
            // Type whatever the oldest enemy wants.
            let next = game
                .enemies()
                .first()
                .and_then(|e| e.word.chars().nth(game.typed().chars().count()));
            if let Some(c) = next {
                game.handle_input(Input::Char(c));
            }
            steps += 1;
        }
        assert_eq!(
            game.phase(),
            Phase::Won,
            "stalled on wave {:?}",
            game.wave()
        );
    }
}
