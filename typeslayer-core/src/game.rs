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
    MAX_PENDING_EVENTS, MAX_STEP, PLAYER_MAX_HP, RECENT_WORDS, SPAWN_JITTER, TOTAL_WAVES,
    WAVE_BONUS, WAVE_HEAL, WORD_PICK_ATTEMPTS,
};
use crate::enemy::{Enemy, EnemyId, EnemyKind};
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

    /// Advances the run by `dt` seconds. Negative, NaN or infinite values are
    /// ignored and long steps are clamped to [`MAX_STEP`].
    pub fn update(&mut self, dt: f32) {
        if self.phase != Phase::Playing || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        let dt = dt.min(MAX_STEP);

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
    pub fn handle_input(&mut self, input: Input) {
        if self.phase != Phase::Playing {
            return;
        }
        match input {
            Input::Backspace => {
                self.typed.pop();
            }
            Input::Clear => self.typed.clear(),
            Input::Char(c) => self.type_char(c),
        }
    }

    // ----- typing ----------------------------------------------------------

    fn type_char(&mut self, c: char) {
        if !c.is_ascii_alphabetic() || self.enemies.is_empty() {
            return;
        }
        let c = c.to_ascii_lowercase();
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
