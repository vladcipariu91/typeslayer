//! Application state: which screen is showing, the current run, and the
//! short-lived visual effects. No drawing and no terminal access happens
//! here, so the whole thing can be driven from tests.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use typeslayer_core::{EnemyKind, Game, GameEvent, Input, Phase, WordBank};

use crate::scores::{ScoreEntry, ScoreStore};

/// Seconds the end screen ignores keys, so a key meant for the game cannot
/// dismiss it.
const END_SCREEN_LOCKOUT: f32 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Title,
    Playing,
    Paused,
    GameOver,
}

/// An entry on the title screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    Play,
    Quit,
}

/// The title screen's entries, top to bottom.
pub const MENU: [MenuItem; 2] = [MenuItem::Play, MenuItem::Quit];

/// A short text that appears where something happened on the field.
#[derive(Debug, Clone, PartialEq)]
pub struct Floater {
    pub lane: f32,
    pub distance: f32,
    pub text: String,
    /// `true` for points and healing, `false` for damage.
    pub good: bool,
    pub ttl: f32,
}

/// A message shown across the middle of the field.
#[derive(Debug, Clone, PartialEq)]
pub struct Banner {
    pub text: String,
    pub ttl: f32,
}

pub struct App {
    screen: Screen,
    bank: WordBank,
    game: Game,
    next_seed: u64,
    scores: ScoreStore,
    last_rank: Option<usize>,
    notice: Option<String>,
    floaters: Vec<Floater>,
    banner: Option<Banner>,
    hit_flash: f32,
    mistake_flash: f32,
    lockout: f32,
    quit: bool,
    menu_index: usize,
}

impl App {
    /// `seed` is used for the first run; each later run in the same session
    /// uses the next number up.
    pub fn new(bank: WordBank, seed: u64, scores: ScoreStore) -> Self {
        let notice = scores.load_warning().map(str::to_string);
        Self {
            screen: Screen::Title,
            game: Game::new(bank.clone(), seed),
            bank,
            next_seed: seed,
            scores,
            last_rank: None,
            notice,
            floaters: Vec::new(),
            banner: None,
            hit_flash: 0.0,
            mistake_flash: 0.0,
            lockout: 0.0,
            quit: false,
            menu_index: 0,
        }
    }

    // ----- state for drawing ----------------------------------------------

    pub fn screen(&self) -> Screen {
        self.screen
    }

    pub fn game(&self) -> &Game {
        &self.game
    }

    pub fn scores(&self) -> &ScoreStore {
        &self.scores
    }

    /// 0-based place the last finished run took in the table, if any.
    pub fn last_rank(&self) -> Option<usize> {
        self.last_rank
    }

    /// A problem worth telling the player about (score file trouble).
    pub fn notice(&self) -> Option<&str> {
        self.notice.as_deref()
    }

    pub fn floaters(&self) -> &[Floater] {
        &self.floaters
    }

    pub fn banner(&self) -> Option<&Banner> {
        self.banner.as_ref()
    }

    /// True for a moment after the player is hit.
    pub fn hit_flash(&self) -> bool {
        self.hit_flash > 0.0
    }

    /// True for a moment after a wrong key.
    pub fn mistake_flash(&self) -> bool {
        self.mistake_flash > 0.0
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    /// Which title-screen entry is selected, as an index into [`MENU`].
    pub fn menu_index(&self) -> usize {
        self.menu_index
    }

    // ----- input -----------------------------------------------------------

    pub fn on_key(&mut self, key: KeyEvent) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if ctrl && matches!(key.code, KeyCode::Char('c' | 'C')) {
            self.quit = true;
            return;
        }

        match self.screen {
            Screen::Title => match key.code {
                KeyCode::Up => self.menu_index = step(self.menu_index, MENU.len(), false),
                KeyCode::Down => self.menu_index = step(self.menu_index, MENU.len(), true),
                KeyCode::Esc | KeyCode::Char('q' | 'Q') => self.quit = true,
                KeyCode::Enter | KeyCode::Char(' ') => match MENU.get(self.menu_index) {
                    Some(MenuItem::Play) => self.start_run(),
                    Some(MenuItem::Quit) => self.quit = true,
                    None => {}
                },
                _ => {}
            },
            Screen::Playing => self.on_game_key(key),
            // Letters do nothing on the screens below: a key meant for an
            // enemy must never quit or restart by accident.
            Screen::Paused => match key.code {
                KeyCode::Enter | KeyCode::Tab => self.screen = Screen::Playing,
                KeyCode::Esc => self.quit = true,
                _ => {}
            },
            Screen::GameOver => {
                if self.lockout > 0.0 {
                    return;
                }
                match key.code {
                    KeyCode::Enter => self.start_run(),
                    KeyCode::Tab => self.screen = Screen::Title,
                    KeyCode::Esc => self.quit = true,
                    _ => {}
                }
            }
        }
    }

    fn on_game_key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let input = match key.code {
            KeyCode::Esc | KeyCode::Tab => {
                self.screen = Screen::Paused;
                return;
            }
            KeyCode::Backspace if ctrl || alt => Input::Clear,
            KeyCode::Backspace => Input::Backspace,
            KeyCode::Char('u' | 'w' | 'U' | 'W') if ctrl => Input::Clear,
            KeyCode::Char(c) if !ctrl && !alt => Input::Char(c),
            _ => return,
        };
        self.game.handle_input(input);
        self.after_game_step();
    }

    // ----- time ------------------------------------------------------------

    /// Tells the app how big the terminal is. A run in progress is paused if
    /// the window is too small to draw it, so the game never plays unseen.
    pub fn set_viewport(&mut self, width: u16, height: u16) {
        let too_small = width < crate::ui::MIN_WIDTH || height < crate::ui::MIN_HEIGHT;
        if too_small && self.screen == Screen::Playing {
            self.screen = Screen::Paused;
        }
    }

    /// Advances everything by `dt` seconds of real time.
    pub fn tick(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.lockout = (self.lockout - dt).max(0.0);
        if self.screen == Screen::Paused {
            return;
        }
        self.hit_flash = (self.hit_flash - dt).max(0.0);
        self.mistake_flash = (self.mistake_flash - dt).max(0.0);
        for floater in &mut self.floaters {
            floater.ttl -= dt;
        }
        self.floaters.retain(|f| f.ttl > 0.0);
        if let Some(banner) = &mut self.banner {
            banner.ttl -= dt;
            if banner.ttl <= 0.0 {
                self.banner = None;
            }
        }

        if self.screen == Screen::Playing {
            self.game.update(dt);
            self.after_game_step();
        }
    }

    // ----- internals -------------------------------------------------------

    fn start_run(&mut self) {
        self.game = Game::new(self.bank.clone(), self.next_seed);
        self.next_seed = self.next_seed.wrapping_add(1);
        self.floaters.clear();
        self.banner = None;
        self.hit_flash = 0.0;
        self.mistake_flash = 0.0;
        self.last_rank = None;
        self.notice = None;
        self.screen = Screen::Playing;
    }

    /// Turns game events into visual effects and notices when the run ends.
    fn after_game_step(&mut self) {
        for event in self.game.drain_events() {
            match event {
                GameEvent::LevelUp { level, hp_gain } => {
                    self.banner = Some(Banner {
                        text: format!("LEVEL {level}   +{hp_gain} max HP"),
                        ttl: 1.6,
                    });
                }
                GameEvent::BossSpawned { number, .. } => {
                    self.banner = Some(Banner {
                        text: format!("BOSS {number} APPROACHES"),
                        ttl: 2.0,
                    });
                }
                GameEvent::BossKilled { bonus, .. } => {
                    self.banner = Some(Banner {
                        text: format!("Boss down  +{bonus}"),
                        ttl: 2.2,
                    });
                }
                GameEvent::Healed {
                    amount,
                    lane,
                    distance,
                } => self.floaters.push(Floater {
                    lane,
                    distance,
                    text: if amount > 0 {
                        format!("+{amount} HP")
                    } else {
                        "full health".to_string()
                    },
                    good: true,
                    ttl: 0.9,
                }),
                // A Medic's points are tiny; its heal floater says enough.
                GameEvent::EnemyKilled {
                    kind: EnemyKind::Medic,
                    ..
                } => {}
                GameEvent::EnemyKilled {
                    lane,
                    distance,
                    points,
                    ..
                } => self.floaters.push(Floater {
                    lane,
                    distance,
                    text: format!("+{points}"),
                    good: true,
                    ttl: 0.7,
                }),
                GameEvent::BossDamaged { words_left, points } => {
                    self.banner = Some(Banner {
                        text: format!("Boss hit  +{points}   {words_left} to go"),
                        ttl: 0.9,
                    });
                }
                GameEvent::PlayerHit { kind, damage, lane } => {
                    self.hit_flash = 0.35;
                    self.floaters.push(Floater {
                        lane,
                        distance: 0.0,
                        text: if kind == EnemyKind::Boss {
                            format!("BOSS HIT  -{damage}")
                        } else {
                            format!("-{damage}")
                        },
                        good: false,
                        ttl: 0.9,
                    });
                }
                GameEvent::Mistake { .. } => self.mistake_flash = 0.15,
                GameEvent::EnemySpawned { .. } | GameEvent::Lost => {}
            }
        }

        if self.screen == Screen::Playing && self.game.phase() != Phase::Playing {
            self.finish_run();
        }
    }

    fn finish_run(&mut self) {
        self.screen = Screen::GameOver;
        self.lockout = END_SCREEN_LOCKOUT;
        self.banner = None;
        self.notice = None;
        self.last_rank = None;
        if self.game.stats().score > 0 {
            let recorded = self.scores.record(ScoreEntry::from_game(&self.game));
            self.last_rank = recorded.rank;
            self.notice = recorded.save_error;
        }
    }
}

/// Moves a menu selection one step, wrapping round.
fn step(index: usize, len: usize, forward: bool) -> usize {
    if len == 0 {
        0
    } else if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let bank = WordBank::builtin().expect("built-in word list");
        App::new(bank, 7, ScoreStore::in_memory())
    }

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn ctrl(app: &mut App, c: char) {
        app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL));
    }

    fn run(app: &mut App, seconds: f32) {
        for _ in 0..(seconds * 30.0) as u32 {
            app.tick(1.0 / 30.0);
        }
    }

    fn run_until_over(app: &mut App) {
        let mut frames = 0u32;
        while app.screen() == Screen::Playing && frames < 30 * 600 {
            app.tick(1.0 / 30.0);
            frames += 1;
        }
        assert_eq!(app.screen(), Screen::GameOver);
    }

    /// Types the word of the thing closest to arriving.
    fn kill_one(app: &mut App) -> bool {
        let word = app
            .game()
            .enemies()
            .iter()
            .min_by(|a, b| a.eta().total_cmp(&b.eta()))
            .map(|e| e.word.clone());
        match word {
            Some(word) => {
                for c in word.chars() {
                    press(app, KeyCode::Char(c));
                }
                true
            }
            None => false,
        }
    }

    #[test]
    fn title_starts_a_run_or_quits() {
        let mut a = app();
        assert_eq!(a.screen(), Screen::Title);
        press(&mut a, KeyCode::Char('x'));
        assert_eq!(a.screen(), Screen::Title);
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::Playing);
        assert_eq!(a.game().seed(), 7);

        let mut b = app();
        press(&mut b, KeyCode::Esc);
        assert!(b.should_quit());

        let mut c = app();
        press(&mut c, KeyCode::Up);
        assert_eq!(MENU.get(c.menu_index()), Some(&MenuItem::Quit), "wraps");
        press(&mut c, KeyCode::Enter);
        assert!(c.should_quit());
    }

    #[test]
    fn ctrl_c_quits_from_anywhere() {
        for setup in [0, 1, 2] {
            let mut a = app();
            if setup >= 1 {
                press(&mut a, KeyCode::Enter);
            }
            if setup >= 2 {
                press(&mut a, KeyCode::Tab);
            }
            ctrl(&mut a, 'c');
            assert!(a.should_quit(), "setup {setup}");
        }
    }

    #[test]
    fn typing_reaches_the_game_and_kills_show_points() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        let word = a.game().enemies()[0].word.clone();
        let mut letters = word.chars();
        press(
            &mut a,
            KeyCode::Char(letters.next().expect("non-empty word")),
        );
        assert_eq!(a.game().typed().len(), 1);
        press(&mut a, KeyCode::Backspace);
        assert_eq!(a.game().typed(), "");

        assert!(kill_one(&mut a));
        assert_eq!(a.game().stats().kills, 1);
        assert_eq!(a.floaters().len(), 1);
        assert!(a.floaters()[0].good && a.floaters()[0].text.starts_with('+'));
        run(&mut a, 1.0);
        assert!(a.floaters().is_empty(), "floaters expire");
    }

    #[test]
    fn key_releases_and_modified_letters_are_not_typed() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        let first = a.game().enemies()[0].word.chars().next().expect("a letter");
        let mut release = KeyEvent::new(KeyCode::Char(first), KeyModifiers::NONE);
        release.kind = KeyEventKind::Release;
        a.on_key(release);
        a.on_key(KeyEvent::new(KeyCode::Char(first), KeyModifiers::ALT));
        assert_eq!(a.game().typed(), "");

        press(&mut a, KeyCode::Char(first));
        assert_eq!(a.game().typed().len(), 1);
        ctrl(&mut a, 'u');
        assert_eq!(a.game().typed(), "");
    }

    #[test]
    fn a_wrong_key_flashes() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        let first = a.game().enemies()[0].word.chars().next().expect("a letter");
        let wrong = if first == 'z' { 'q' } else { 'z' };
        // Only one enemy is out, so any other letter is a mistake.
        assert_eq!(a.game().enemies().len(), 1);
        press(&mut a, KeyCode::Char(wrong));
        assert!(a.mistake_flash());
        run(&mut a, 0.5);
        assert!(!a.mistake_flash());
    }

    #[test]
    fn pause_freezes_the_game_and_ignores_letters() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        press(&mut a, KeyCode::Tab);
        assert_eq!(a.screen(), Screen::Paused);

        let before = (*a.game().stats(), a.game().enemies().to_vec());
        run(&mut a, 30.0);
        for c in "quit the game now".chars() {
            press(&mut a, KeyCode::Char(c));
        }
        assert_eq!((*a.game().stats(), a.game().enemies().to_vec()), before);
        assert_eq!(a.screen(), Screen::Paused);
        assert!(!a.should_quit());

        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::Playing);
        press(&mut a, KeyCode::Esc);
        assert_eq!(a.screen(), Screen::Paused, "Esc pauses first");
        press(&mut a, KeyCode::Esc);
        assert!(a.should_quit(), "Esc from pause quits");
    }

    #[test]
    fn dying_shows_game_over_and_records_the_score() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        assert!(kill_one(&mut a));
        run_until_over(&mut a);
        assert_eq!(a.game().phase(), Phase::Lost);
        assert_eq!(a.last_rank(), Some(0));
        assert_eq!(a.scores().board().entries().len(), 1);

        // Keys typed in the heat of the moment do not dismiss the screen.
        a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        for c in "quest".chars() {
            a.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
        }
        assert_eq!(a.screen(), Screen::GameOver);
        assert!(!a.should_quit());

        run(&mut a, 1.0);
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::Playing);
        assert_eq!(a.game().seed(), 8, "the next run uses the next seed");
        assert_eq!(a.game().stats().score, 0);
    }

    #[test]
    fn a_scoreless_run_is_not_recorded() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run_until_over(&mut a);
        assert_eq!(a.last_rank(), None);
        assert!(a.scores().board().entries().is_empty());
        run(&mut a, 1.0);
        press(&mut a, KeyCode::Tab);
        assert_eq!(a.screen(), Screen::Title);
    }

    #[test]
    fn a_long_run_levels_up_meets_a_boss_and_still_ends() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        let mut banners: Vec<String> = Vec::new();
        let mut healed = false;
        let mut frames = 0u32;
        // Play far better than a person could for four minutes, then stop
        // typing: with no way to win, the run must end in a game over.
        while a.screen() == Screen::Playing && frames < 30 * 900 {
            a.tick(1.0 / 30.0);
            if frames < 30 * 240 && frames.is_multiple_of(6) {
                kill_one(&mut a);
            }
            if let Some(banner) = a.banner()
                && banners.last() != Some(&banner.text)
            {
                banners.push(banner.text.clone());
            }
            healed |= a
                .floaters()
                .iter()
                .any(|f| f.text.ends_with("HP") || f.text == "full health");
            frames += 1;
        }
        assert_eq!(a.screen(), Screen::GameOver);
        assert_eq!(a.game().phase(), Phase::Lost);
        assert!(a.game().level() >= 8);
        assert!(a.game().stats().bosses_killed >= 1);
        assert!(
            banners.iter().any(|b| b.starts_with("LEVEL 2")),
            "{banners:?}"
        );
        assert!(
            banners.iter().any(|b| b == "BOSS 1 APPROACHES"),
            "{banners:?}"
        );
        assert!(
            banners.iter().any(|b| b.starts_with("Boss down")),
            "{banners:?}"
        );
        assert!(healed, "a Medic's word should show a heal");
        assert_eq!(a.last_rank(), Some(0));
        let entry = a.scores().board().entries()[0];
        assert_eq!(entry.level, a.game().level());
        assert!(entry.seconds >= 240 && entry.accuracy == 100);
    }

    #[test]
    fn a_window_too_small_to_draw_pauses_the_run() {
        let mut a = app();
        a.set_viewport(10, 5);
        assert_eq!(a.screen(), Screen::Title, "only a live run is paused");
        press(&mut a, KeyCode::Enter);
        a.set_viewport(crate::ui::MIN_WIDTH, crate::ui::MIN_HEIGHT);
        assert_eq!(a.screen(), Screen::Playing);
        a.set_viewport(crate::ui::MIN_WIDTH - 1, crate::ui::MIN_HEIGHT);
        assert_eq!(a.screen(), Screen::Paused);
        a.set_viewport(200, 60);
        assert_eq!(a.screen(), Screen::Paused, "resuming is the player's call");
    }

    #[test]
    fn nonsense_time_steps_are_ignored() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        let before = a.game().stats().elapsed;
        for dt in [f32::NAN, -1.0, 0.0, f32::INFINITY] {
            a.tick(dt);
        }
        assert_eq!(a.game().stats().elapsed, before);
    }
}
