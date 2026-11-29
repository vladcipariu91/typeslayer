//! The real-time game: one [`Game`] is one run.
//!
//! A frontend drives it with three calls: [`Game::handle_input`] for each key,
//! [`Game::update`] with the seconds elapsed since the last frame, and
//! [`Game::drain_events`] to learn what happened. Everything else is read-only
//! state for drawing.
//!
//! A run has no rounds and no finish line. Difficulty rises with time
//! survived (see [`crate::ramp`]), a boss turns up every few minutes, and the
//! run ends when the player's health reaches zero.

use std::collections::VecDeque;

use rand::RngExt;
use rand::seq::IndexedRandom;

use crate::balance::{
    BOSS_BONUS, BOSS_DAMAGE_FRACTION, BOSS_INTERVAL, BOSS_KNOCKBACK, BOSS_MAX_MINIONS,
    BOSS_MINION_SPEED, COMBO_CAP, COMBO_STEP, FIRST_SPAWN_DELAY, LEVEL_HP_GAIN, LEVEL_SECONDS,
    MAX_PENDING_EVENTS, MAX_REPLAY_INPUTS, MAX_STEP, MEDIC_HEAL, MEDIC_INTERVAL, PLAYER_MAX_HP,
    RECENT_WORDS, RULES_VERSION, SPAWN_JITTER, TICK_SECONDS, WORD_PICK_ATTEMPTS,
};
use crate::enemy::{Enemy, EnemyId, EnemyKind};
use crate::ramp;
use crate::replay::Replay;
use crate::words::{Difficulty, WordBank};
use crate::{GameRng, seeded_rng};

/// Whether the run is still going. There is no way to win: a run lasts until
/// the player's health runs out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Playing,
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
    /// A new level was reached: maximum health went up by `hp_gain` and the
    /// player was healed by the same amount.
    LevelUp {
        level: u32,
        hp_gain: i32,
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
    /// A Medic's word was typed. `amount` is what was actually restored,
    /// which is 0 at full health.
    Healed {
        amount: i32,
        lane: f32,
        distance: f32,
    },
    /// The `number`-th boss of the run has appeared.
    BossSpawned {
        number: u32,
        words: u32,
    },
    /// The boss lost a word but is still alive.
    BossDamaged {
        words_left: u32,
        points: u64,
    },
    /// The boss is dead. Follows its `EnemyKilled`.
    BossKilled {
        number: u32,
        bonus: u64,
    },
    /// An enemy reached the player.
    PlayerHit {
        kind: EnemyKind,
        damage: i32,
        lane: f32,
    },
    /// A letter was typed that matches nothing on the field.
    Mistake {
        typed: char,
    },
    Lost,
}

/// The player's health.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Player {
    pub hp: i32,
    /// Starts at [`PLAYER_MAX_HP`] and grows with every level.
    pub max_hp: i32,
}

/// Running totals for a run.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stats {
    pub score: u64,
    /// Words in a row without a mistake or taking a hit.
    pub combo: u32,
    pub max_combo: u32,
    /// Hostile enemies killed. Medics are not counted.
    pub kills: u32,
    pub bosses_killed: u32,
    /// Letter keys pressed while something was on the field.
    pub keystrokes: u32,
    /// Of those, how many extended a matching word.
    pub correct_keystrokes: u32,
    pub damage_taken: i32,
    /// Health restored by Medics.
    pub healed: i32,
    /// Seconds of play, excluding anything the frontend did not pass to
    /// `update` (pauses, menus).
    pub elapsed: f32,
    /// Seconds during which something was on the field. WPM is measured
    /// against this so the quiet opening does not drag it down.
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

/// Where the run stands on its way up the difficulty ramp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    /// Current level, starting at 1.
    pub level: u32,
    /// Seconds until the next level.
    pub next_level_in: f32,
    /// Whether a boss is on the field.
    pub boss_active: bool,
    /// Seconds of normal play until the next boss. Frozen while one is out.
    pub next_boss_in: f32,
    /// How many bosses have appeared so far.
    pub bosses_seen: u32,
}

/// Where an enemy's word comes from.
#[derive(Debug, Clone, Copy)]
enum WordSource {
    Tier(Difficulty),
    Medical,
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
    level: u32,
    /// Seconds until the next ordinary enemy.
    spawn_timer: f32,
    /// Seconds until the next Medic.
    medic_timer: f32,
    /// Seconds of boss-free play until the next boss.
    boss_timer: f32,
    bosses_seen: u32,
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
    /// Starts a run. The same bank and seed, fed the same inputs on the same
    /// ticks, always produce the same run.
    pub fn new(bank: WordBank, seed: u64) -> Self {
        let mut rng = seeded_rng(seed);
        let (low, high) = MEDIC_INTERVAL;
        let medic_timer = rng.random_range(low..high);
        Self {
            rng,
            seed,
            bank,
            player: Player {
                hp: PLAYER_MAX_HP,
                max_hp: PLAYER_MAX_HP,
            },
            enemies: Vec::new(),
            next_id: 0,
            typed: String::new(),
            level: 1,
            spawn_timer: FIRST_SPAWN_DELAY,
            medic_timer,
            boss_timer: BOSS_INTERVAL,
            bosses_seen: 0,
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

    /// Current level, starting at 1 and rising with time survived.
    pub fn level(&self) -> u32 {
        self.level
    }

    /// Everything on the field, oldest first: enemies and Medics alike.
    pub fn enemies(&self) -> &[Enemy] {
        &self.enemies
    }

    /// The letters typed so far. Always a prefix of at least one word on the
    /// field, or empty.
    pub fn typed(&self) -> &str {
        &self.typed
    }

    pub fn progress(&self) -> Progress {
        let into_level = self.stats.elapsed.rem_euclid(LEVEL_SECONDS);
        Progress {
            level: self.level,
            next_level_in: (LEVEL_SECONDS - into_level).max(0.0),
            boss_active: self.boss_alive(),
            next_boss_in: self.boss_timer.max(0.0),
            bosses_seen: self.bosses_seen,
        }
    }

    /// Takes every event recorded since the last call.
    pub fn drain_events(&mut self) -> Vec<GameEvent> {
        std::mem::take(&mut self.events)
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

        self.step_level();
        self.step_spawning(dt);
        self.step_enemies(dt);
        self.resolve_arrivals();
        self.prune_typed();

        if self.player.hp <= 0 {
            self.player.hp = 0;
            self.phase = Phase::Lost;
            self.typed.clear();
            self.push_event(GameEvent::Lost);
        }
    }

    /// Applies one player action. Ignored once the run is over.
    ///
    /// Inputs that change nothing (a symbol, a letter with nothing on the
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

    // ----- typing ----------------------------------------------------------

    /// `c` is a lower-case letter and the field is not empty; both are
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

        // A completed word hits the closest thing carrying it.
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
        let next_word = self.pick_word(WordSource::Tier(Difficulty::Hard));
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
        if enemy.kind.is_hostile() {
            self.stats.kills += 1;
        }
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
            EnemyKind::Medic => {
                let amount = MEDIC_HEAL.min(self.player.max_hp - self.player.hp).max(0);
                self.player.hp += amount;
                self.stats.healed += amount;
                self.push_event(GameEvent::Healed {
                    amount,
                    lane: enemy.lane,
                    distance: enemy.distance,
                });
            }
            EnemyKind::Boss => {
                let bonus = BOSS_BONUS.saturating_mul(u64::from(enemy.boss_number));
                self.stats.score = self.stats.score.saturating_add(bonus);
                self.stats.bosses_killed += 1;
                self.push_event(GameEvent::BossKilled {
                    number: enemy.boss_number,
                    bonus,
                });
            }
            _ => {}
        }
    }

    /// Drops the typed prefix if the thing it was aimed at is gone.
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

    // ----- levels and spawning ---------------------------------------------

    fn step_level(&mut self) {
        let reached = ramp::level_at(self.stats.elapsed);
        while self.level < reached {
            self.level += 1;
            self.player.max_hp = self.player.max_hp.saturating_add(LEVEL_HP_GAIN);
            self.player.hp = self
                .player
                .hp
                .saturating_add(LEVEL_HP_GAIN)
                .min(self.player.max_hp);
            self.push_event(GameEvent::LevelUp {
                level: self.level,
                hp_gain: LEVEL_HP_GAIN,
            });
        }
    }

    fn boss_alive(&self) -> bool {
        self.enemies.iter().any(|e| e.kind == EnemyKind::Boss)
    }

    fn step_spawning(&mut self, dt: f32) {
        // Medics keep coming whatever else is going on.
        self.medic_timer -= dt;
        if self.medic_timer <= 0.0 {
            let lane = self.pick_lane();
            let speed = ramp::base_speed(self.stats.elapsed);
            self.spawn(EnemyKind::Medic, lane, 1.0, speed);
            let (low, high) = MEDIC_INTERVAL;
            self.medic_timer += self.rng.random_range(low..high);
        }

        // A boss replaces the ordinary stream of enemies with its own
        // minions, and the countdown to the next boss waits until it is gone.
        if self.boss_alive() {
            return;
        }
        self.boss_timer -= dt;
        if self.boss_timer <= 0.0 {
            self.boss_timer = BOSS_INTERVAL;
            self.spawn_boss();
            return;
        }

        self.spawn_timer -= dt;
        if self.spawn_timer <= 0.0 {
            let kind = ramp::pick_kind(self.level, &mut self.rng);
            let lane = self.pick_lane();
            let speed = ramp::base_speed(self.stats.elapsed);
            self.spawn(kind, lane, 1.0, speed);
            let (low, high) = SPAWN_JITTER;
            let jitter = self.rng.random_range(low..high);
            self.spawn_timer += ramp::spawn_interval(self.stats.elapsed) * jitter;
        }
    }

    fn spawn_boss(&mut self) {
        let number = self.bosses_seen.saturating_add(1);
        let plan = ramp::boss_plan(number);
        let Some(id) = self.spawn(EnemyKind::Boss, 0.5, 1.0, plan.speed) else {
            return;
        };
        self.bosses_seen = number;
        if let Some(boss) = self.enemies.iter_mut().find(|e| e.id == id) {
            boss.words_left = plan.words.max(1);
            boss.boss_number = number;
            boss.minion_interval = plan.minion_interval;
            boss.minion_timer = plan.minion_interval;
        }
        self.push_event(GameEvent::BossSpawned {
            number,
            words: plan.words,
        });
    }

    fn step_enemies(&mut self, dt: f32) {
        let minions = self
            .enemies
            .iter()
            .filter(|e| e.kind.is_hostile() && e.kind != EnemyKind::Boss)
            .count();
        let mut summon = false;
        for enemy in &mut self.enemies {
            enemy.advance(dt);
            if enemy.kind == EnemyKind::Boss {
                enemy.minion_timer -= dt;
                if enemy.minion_timer <= 0.0 {
                    enemy.minion_timer += enemy.minion_interval;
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
            let speed = ramp::base_speed(self.stats.elapsed) * BOSS_MINION_SPEED;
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
            let damage = match enemy.kind {
                // A Medic that is not caught just leaves.
                EnemyKind::Medic => continue,
                EnemyKind::Boss => {
                    ((self.player.max_hp as f32 * BOSS_DAMAGE_FRACTION).ceil() as i32).max(1)
                }
                kind => kind.damage(),
            };
            self.player.hp = self.player.hp.saturating_sub(damage);
            self.stats.damage_taken = self.stats.damage_taken.saturating_add(damage);
            self.stats.combo = 0;
            self.push_event(GameEvent::PlayerHit {
                kind: enemy.kind,
                damage,
                lane: enemy.lane,
            });
        }
    }

    /// Adds something to the field with a freshly picked word. Returns `None`
    /// only if no word could be found, which a valid [`WordBank`] rules out.
    fn spawn(&mut self, kind: EnemyKind, lane: f32, distance: f32, speed: f32) -> Option<EnemyId> {
        let source = match (kind, kind.fixed_tier()) {
            (EnemyKind::Medic, _) => WordSource::Medical,
            (_, Some(tier)) => WordSource::Tier(tier),
            (_, None) => WordSource::Tier(ramp::grunt_tier(self.stats.elapsed, &mut self.rng)),
        };
        let word = self.pick_word(source)?;
        let id = EnemyId(self.next_id);
        self.next_id = self.next_id.wrapping_add(1);
        self.remember(word.clone());
        self.enemies.push(Enemy {
            id,
            kind,
            word,
            lane: lane.clamp(0.0, 1.0),
            distance,
            words_left: 1,
            speed,
            age: 0.0,
            boss_number: 0,
            minion_timer: 0.0,
            minion_interval: 0.0,
        });
        self.push_event(GameEvent::EnemySpawned { id, kind });
        Some(id)
    }

    /// Chooses a word that can be typed unambiguously.
    ///
    /// Preference order: a word whose first letter nothing on the field uses
    /// and that was not seen recently; then any word that is not a prefix of
    /// (or prefixed by) a live word; then, for tiny custom lists, anything.
    fn pick_word(&mut self, source: WordSource) -> Option<String> {
        let words = match source {
            WordSource::Tier(tier) => self.bank.words(tier),
            WordSource::Medical => self.bank.medical(),
        };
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

    /// Picks a lane away from things that have only just spawned, so words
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

    const FAR: f32 = 1.0e9;

    fn bank() -> WordBank {
        WordBank::builtin().expect("built-in word list")
    }

    /// A game where nothing spawns on its own.
    fn quiet_game() -> Game {
        let mut game = Game::new(bank(), 1);
        game.spawn_timer = FAR;
        game.medic_timer = FAR;
        game.boss_timer = FAR;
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
            words_left: 1,
            speed: 0.1,
            age: 0.0,
            boss_number: 0,
            minion_timer: 0.0,
            minion_interval: 0.0,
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
    fn a_new_game_is_quiet_for_a_moment() {
        let game = Game::new(bank(), 42);
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.seed(), 42);
        assert_eq!(game.level(), 1);
        assert_eq!(game.player().hp, PLAYER_MAX_HP);
        assert_eq!(game.player().max_hp, PLAYER_MAX_HP);
        assert!(game.enemies().is_empty());
        assert_eq!(game.typed(), "");
        let progress = game.progress();
        assert_eq!(progress.level, 1);
        assert!(!progress.boss_active);
        assert_eq!(progress.next_boss_in, BOSS_INTERVAL);
        assert_eq!(progress.next_level_in, LEVEL_SECONDS);
    }

    #[test]
    fn enemies_start_arriving_after_the_opening_delay() {
        let mut game = Game::new(bank(), 42);
        run(&mut game, FIRST_SPAWN_DELAY - 0.2);
        assert!(game.enemies().is_empty());
        run(&mut game, 0.5);
        assert_eq!(game.enemies().len(), 1);
        assert!(
            game.drain_events()
                .iter()
                .any(|e| matches!(e, GameEvent::EnemySpawned { .. }))
        );
        assert!(game.drain_events().is_empty());
        let enemy = &game.enemies()[0];
        assert_eq!(enemy.kind, EnemyKind::Grunt);
        assert!(enemy.distance > 0.9 && enemy.eta().is_finite());
    }

    #[test]
    fn enemies_keep_coming_faster_with_no_rounds_or_breaks() {
        let mut game = Game::new(bank(), 8);
        game.player.hp = i32::MAX / 2;
        game.player.max_hp = i32::MAX / 2;
        game.boss_timer = FAR;
        let mut spawned_in_minute = [0u32; 4];
        let mut longest_gap = 0.0f32;
        let mut since_last = 0.0f32;
        for count in &mut spawned_in_minute {
            for _ in 0..(60 * 60) {
                game.tick();
                since_last += TICK_SECONDS;
                for event in game.drain_events() {
                    if matches!(event, GameEvent::EnemySpawned { kind, .. } if kind.is_hostile()) {
                        *count += 1;
                        longest_gap = longest_gap.max(since_last);
                        since_last = 0.0;
                    }
                }
            }
        }
        assert!(
            spawned_in_minute.windows(2).all(|pair| pair[1] > pair[0]),
            "{spawned_in_minute:?}"
        );
        assert!(
            longest_gap < 4.5,
            "a {longest_gap}s lull looks like a round break"
        );
    }

    #[test]
    fn each_level_raises_max_health_and_heals() {
        let mut game = quiet_game();
        game.player.hp = 40;
        run(&mut game, LEVEL_SECONDS - 0.5);
        assert_eq!(game.level(), 1);
        assert_eq!(game.player().max_hp, PLAYER_MAX_HP);

        run(&mut game, 1.0);
        assert_eq!(game.level(), 2);
        assert_eq!(game.player().max_hp, PLAYER_MAX_HP + LEVEL_HP_GAIN);
        assert_eq!(game.player().hp, 40 + LEVEL_HP_GAIN);
        assert!(game.drain_events().contains(&GameEvent::LevelUp {
            level: 2,
            hp_gain: LEVEL_HP_GAIN
        }));

        // At full health the gain still lands: the ceiling moves with it.
        game.player.hp = game.player.max_hp;
        run(&mut game, LEVEL_SECONDS);
        assert_eq!(game.level(), 3);
        assert_eq!(game.player().max_hp, PLAYER_MAX_HP + 2 * LEVEL_HP_GAIN);
        assert_eq!(game.player().hp, game.player().max_hp);
        let progress = game.progress();
        assert!(progress.next_level_in > 0.0 && progress.next_level_in <= LEVEL_SECONDS);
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
        put(&mut game, EnemyKind::Brute, "elephant", 0.0005);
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
        put(&mut game, EnemyKind::Grunt, "cat", 0.0005);
        put(&mut game, EnemyKind::Grunt, "dog", 0.9);
        game.update(0.05);
        assert_eq!(game.phase(), Phase::Lost);
        assert_eq!(game.player().hp, 0);
        assert_eq!(game.drain_events().last(), Some(&GameEvent::Lost));

        let before = (game.stats, game.enemies.clone(), game.ticks);
        type_str(&mut game, "dog");
        game.update(0.05);
        game.tick();
        assert_eq!((game.stats, game.enemies.clone(), game.ticks), before);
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
            assert!(kind.score_per_letter() > 0);
            assert_eq!(kind.damage() > 0, kind.is_hostile(), "{}", kind.name());
        }
    }

    #[test]
    fn medics_carry_medical_words_and_arrive_on_their_own_clock() {
        let mut game = Game::new(bank(), 5);
        game.spawn_timer = FAR;
        game.boss_timer = FAR;
        game.player.hp = 1;
        run(&mut game, MEDIC_INTERVAL.1 + 0.5);
        let medics: Vec<_> = game
            .enemies()
            .iter()
            .filter(|e| e.kind == EnemyKind::Medic)
            .collect();
        assert_eq!(medics.len(), 1);
        let bank = bank();
        assert!(
            bank.medical().contains(&medics[0].word),
            "{}",
            medics[0].word
        );
    }

    #[test]
    fn typing_a_medical_word_restores_health() {
        let mut game = quiet_game();
        game.player.hp = 50;
        game.stats.combo = 4;
        put(&mut game, EnemyKind::Medic, "bandage", 0.5);
        type_str(&mut game, "bandage");

        assert_eq!(game.player().hp, 50 + MEDIC_HEAL);
        assert_eq!(game.stats().healed, MEDIC_HEAL);
        assert_eq!(game.stats().kills, 0, "a Medic is not a kill");
        assert_eq!(game.stats().combo, 5, "but it keeps the combo going");
        assert!(game.stats().score > 0);
        assert!(game.enemies().is_empty());
        assert!(game.drain_events().iter().any(|e| matches!(
            e,
            GameEvent::Healed { amount, .. } if *amount == MEDIC_HEAL
        )));

        // Healing stops at the maximum.
        game.player.hp = game.player.max_hp - 4;
        put(&mut game, EnemyKind::Medic, "suture", 0.5);
        type_str(&mut game, "suture");
        assert_eq!(game.player().hp, game.player().max_hp);
        assert_eq!(game.stats().healed, MEDIC_HEAL + 4);
    }

    #[test]
    fn a_missed_medic_leaves_without_harm() {
        let mut game = quiet_game();
        game.stats.combo = 6;
        put(&mut game, EnemyKind::Medic, "bandage", 0.0005);
        type_str(&mut game, "ban");
        game.update(0.05);
        assert!(game.enemies().is_empty());
        assert_eq!(game.player().hp, PLAYER_MAX_HP);
        assert_eq!(game.stats().damage_taken, 0);
        assert_eq!(game.stats().combo, 6, "missing a Medic is not a mistake");
        assert_eq!(game.typed(), "");
        assert!(
            !game
                .drain_events()
                .iter()
                .any(|e| matches!(e, GameEvent::PlayerHit { .. }))
        );
    }

    #[test]
    fn a_boss_appears_on_schedule_and_pauses_ordinary_spawns() {
        let mut game = Game::new(bank(), 3);
        game.player.hp = i32::MAX / 2;
        game.player.max_hp = i32::MAX / 2;
        run(&mut game, BOSS_INTERVAL - 1.0);
        assert!(!game.progress().boss_active);
        assert!(game.progress().next_boss_in < 1.5);
        game.drain_events();

        run(&mut game, 1.5);
        let progress = game.progress();
        assert!(progress.boss_active);
        assert_eq!(progress.bosses_seen, 1);
        let plan = ramp::boss_plan(1);
        assert!(game.drain_events().contains(&GameEvent::BossSpawned {
            number: 1,
            words: plan.words
        }));
        let boss = game
            .enemies()
            .iter()
            .find(|e| e.kind == EnemyKind::Boss)
            .expect("a boss");
        assert_eq!(boss.words_left, plan.words);

        // While it lives, only its minions (Runners and Grunts) and Medics
        // arrive, and the next-boss clock does not move.
        let frozen = game.progress().next_boss_in;
        for _ in 0..(10 * 60) {
            game.tick();
            for enemy in &mut game.enemies {
                enemy.distance = enemy.distance.max(0.5);
            }
        }
        assert_eq!(game.progress().next_boss_in, frozen);
        for event in game.drain_events() {
            if let GameEvent::EnemySpawned { kind, .. } = event {
                assert!(
                    matches!(
                        kind,
                        EnemyKind::Runner | EnemyKind::Grunt | EnemyKind::Medic
                    ),
                    "{kind:?} spawned during a boss"
                );
            }
        }
    }

    #[test]
    fn a_boss_summons_a_limited_number_of_minions() {
        let mut game = quiet_game();
        game.boss_timer = 0.01;
        game.update(0.05);
        // Freeze everything in place so nothing arrives during the test.
        for _ in 0..(60 * 60) {
            game.tick();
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
    }

    #[test]
    fn a_boss_takes_every_word_then_pays_out_and_play_resumes() {
        let mut game = quiet_game();
        game.boss_timer = 0.01;
        game.update(0.05);
        game.drain_events();
        let total = ramp::boss_plan(1).words;
        assert_eq!(game.enemies()[0].kind, EnemyKind::Boss);

        game.enemies[0].distance = 0.5;
        let first = game.enemies()[0].word.clone();
        type_str(&mut game, &first);
        let boss = &game.enemies()[0];
        assert_eq!(boss.words_left, total - 1);
        assert_ne!(boss.word, first);
        assert!((boss.distance - (0.5 + BOSS_KNOCKBACK)).abs() < 1e-6);
        assert_eq!(game.stats().kills, 0);
        assert!(game.drain_events().iter().any(
            |e| matches!(e, GameEvent::BossDamaged { words_left, .. } if *words_left == total - 1)
        ));

        for _ in 1..total {
            let word = game
                .enemies()
                .iter()
                .find(|e| e.kind == EnemyKind::Boss)
                .expect("boss still alive")
                .word
                .clone();
            type_str(&mut game, &word);
        }
        assert_eq!(
            game.phase(),
            Phase::Playing,
            "killing a boss does not end the run"
        );
        assert!(!game.progress().boss_active);
        assert_eq!(game.stats().bosses_killed, 1);
        assert_eq!(game.stats().kills, 1);
        assert!(game.stats().score > BOSS_BONUS);
        assert!(game.drain_events().contains(&GameEvent::BossKilled {
            number: 1,
            bonus: BOSS_BONUS
        }));
        assert_eq!(game.progress().next_boss_in, BOSS_INTERVAL);

        // The second boss is tougher.
        game.boss_timer = 0.01;
        game.update(0.05);
        let second = game
            .enemies()
            .iter()
            .find(|e| e.kind == EnemyKind::Boss)
            .expect("second boss");
        assert_eq!(second.words_left, ramp::boss_plan(2).words);
        assert!(second.words_left > total);
        assert_eq!(game.progress().bosses_seen, 2);
    }

    #[test]
    fn an_arriving_boss_takes_half_of_max_health_and_leaves() {
        let mut game = quiet_game();
        game.player.max_hp = 160;
        game.player.hp = 160;
        game.boss_timer = 0.01;
        game.update(0.05);
        game.enemies[0].distance = 0.0001;
        game.update(0.05);
        assert_eq!(game.phase(), Phase::Playing);
        assert_eq!(game.player().hp, 80);
        assert!(!game.progress().boss_active);
        assert_eq!(game.stats().bosses_killed, 0);

        // Weakened, the same hit is fatal.
        game.player.hp = 60;
        game.boss_timer = 0.01;
        game.update(0.05);
        let boss = game
            .enemies
            .iter_mut()
            .find(|e| e.kind == EnemyKind::Boss)
            .expect("second boss");
        boss.distance = 0.0001;
        game.update(0.05);
        assert_eq!(game.phase(), Phase::Lost);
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
    fn only_time_with_something_on_the_field_counts_towards_wpm() {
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
        game.player.max_hp = i32::MAX / 2;
        game.player.hp = i32::MAX / 2;
        for _ in 0..(240 * 60) {
            game.tick();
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
        assert!(game.level() >= 8, "the run should have progressed");
        assert!(game.progress().bosses_seen >= 1);
    }

    #[test]
    fn same_seed_and_inputs_give_the_same_run() {
        let play = |seed| {
            let mut game = Game::new(bank(), seed);
            for step in 0..4000u32 {
                game.tick();
                if step.is_multiple_of(6) {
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
        let tiny = WordBank::parse("[easy]\nab\n[medium]\nabc\n[hard]\nabcd\n[medical]\nabcde\n")
            .expect("valid");
        let mut game = Game::new(tiny, 5);
        // Type whatever the oldest thing on the field wants, forever. With
        // one word per tier everything clashes, yet the run must still go
        // through levels and bosses and, eventually, end.
        while game.phase() == Phase::Playing && game.ticks() < 60 * 60 * 40 {
            game.tick();
            if game.ticks().is_multiple_of(4) {
                let next = game
                    .enemies()
                    .first()
                    .and_then(|e| e.word.chars().nth(game.typed().chars().count()));
                if let Some(c) = next {
                    game.handle_input(Input::Char(c));
                }
            }
        }
        assert!(game.level() >= 5, "stalled at level {}", game.level());
        assert!(game.progress().bosses_seen >= 1);
        assert_eq!(game.phase(), Phase::Lost, "the ramp must end every run");
    }
}
