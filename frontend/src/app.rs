//! Application state: which screen is showing, the current run, the online
//! conversation, and the short-lived visual effects. No drawing and no
//! terminal access happens here, so the whole thing can be driven from tests.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use typeslayer_core::balance::RULES_VERSION;
use typeslayer_core::{EnemyKind, Game, GameEvent, Input, Phase, WordBank};

use crate::online::profiles::{Profile, ProfileStore};
use crate::online::{ApiError, Board, Online, Reply, Submitted, Top};
use crate::scores::{ScoreEntry, ScoreStore};

/// Seconds the end screen ignores keys, so a key meant for the game cannot
/// dismiss it.
const END_SCREEN_LOCKOUT: f32 = 0.6;
/// How many times a submission is tried before giving up.
const SUBMIT_ATTEMPTS: u32 = 3;
/// Seconds between those tries.
const SUBMIT_RETRY_DELAY: f32 = 2.0;
/// Longest name the server accepts.
pub const MAX_NAME_LENGTH: usize = 16;
const MIN_NAME_LENGTH: usize = 3;
/// A recovery code is 20 characters plus separators; allow some slack.
const MAX_CODE_LENGTH: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Title,
    Playing,
    Paused,
    GameOver,
    /// Waiting for the server to say what today's run is.
    Connecting,
    /// Choosing a new name.
    NameEntry,
    /// Signing in to an existing name with its recovery code.
    Recover,
    /// Showing a recovery code for the player to write down.
    ShowCode,
    /// The names on this computer.
    Players,
    Leaderboard,
}

/// An entry on the title screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    /// A local run on a random seed. Not ranked.
    Play,
    /// Today's shared run, submitted to the leaderboard.
    Daily,
    Leaderboard,
    /// Shows who is playing and opens the list of names.
    Player,
    Quit,
}

/// An entry on the players screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayersItem {
    /// One of the names on this computer, by position.
    Select(usize),
    Add,
    Recover,
    /// Get a fresh recovery code for the current player.
    NewCode,
    Back,
}

/// What became of a run's leaderboard submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submission {
    /// The run was not a daily run.
    NotRanked,
    Sending,
    Accepted(Submitted),
    Failed(String),
}

/// Where to go once a name has been set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Title,
    Daily,
    Players,
}

/// What the leaderboard screen is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardView {
    pub board: Board,
    pub loading: bool,
    /// Each board once fetched: the entries, or why they could not be had.
    pub daily: Option<Result<Top, String>>,
    pub all_time: Option<Result<Top, String>>,
}

impl BoardView {
    fn new() -> Self {
        Self {
            board: Board::Daily,
            loading: false,
            daily: None,
            all_time: None,
        }
    }

    /// The fetched contents of the board being shown, if any.
    pub fn shown(&self) -> Option<&Result<Top, String>> {
        match self.board {
            Board::Daily => self.daily.as_ref(),
            Board::AllTime => self.all_time.as_ref(),
        }
    }
}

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

/// Everything the app needs to go online. `online: None` means this build or
/// this launch has no leaderboard; the game is then purely local.
pub struct OnlineSetup {
    pub online: Option<Online>,
    pub profiles: ProfileStore,
    /// The word list daily runs use: always the built-in one, whatever
    /// `--words` says, because the server verifies with it.
    pub ranked_bank: WordBank,
}

impl OnlineSetup {
    /// No leaderboard at all.
    pub fn offline(ranked_bank: WordBank) -> Self {
        Self {
            online: None,
            profiles: ProfileStore::in_memory(),
            ranked_bank,
        }
    }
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

    // ----- menus -----
    menu_index: usize,
    players_index: usize,

    // ----- online -----
    online: Option<Online>,
    profiles: ProfileStore,
    ranked_bank: WordBank,
    /// The date of the daily run being played or just finished.
    ranked_date: Option<String>,
    submission: Submission,
    /// The replay being submitted, kept for retries: (date, replay).
    pending_replay: Option<(String, String)>,
    submit_attempts: u32,
    submit_retry_in: f32,
    next: Next,
    name_input: String,
    code_input: String,
    /// On the recover screen: 0 is the name field, 1 the code field.
    recover_field: usize,
    form_error: Option<String>,
    /// A request from a form is in flight; its keys are ignored meanwhile.
    busy: bool,
    /// A recovery code to show: (name, code).
    shown_code: Option<(String, String)>,
    board: BoardView,
}

impl App {
    /// `seed` is used for the first local run; each later one in the same
    /// session uses the next number up.
    pub fn new(bank: WordBank, seed: u64, scores: ScoreStore, setup: OnlineSetup) -> Self {
        let notice = scores
            .load_warning()
            .or(setup.profiles.load_warning())
            .map(str::to_string);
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
            players_index: 0,
            online: setup.online,
            profiles: setup.profiles,
            ranked_bank: setup.ranked_bank,
            ranked_date: None,
            submission: Submission::NotRanked,
            pending_replay: None,
            submit_attempts: 0,
            submit_retry_in: 0.0,
            next: Next::Title,
            name_input: String::new(),
            code_input: String::new(),
            recover_field: 0,
            form_error: None,
            busy: false,
            shown_code: None,
            board: BoardView::new(),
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

    /// 0-based place the last finished run took in the local table, if any.
    pub fn last_rank(&self) -> Option<usize> {
        self.last_rank
    }

    /// A problem worth telling the player about.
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

    /// Whether this launch has a leaderboard to talk to.
    pub fn online_enabled(&self) -> bool {
        self.online.is_some()
    }

    /// The title screen's entries, top to bottom.
    pub fn menu(&self) -> Vec<MenuItem> {
        if self.online_enabled() {
            vec![
                MenuItem::Play,
                MenuItem::Daily,
                MenuItem::Leaderboard,
                MenuItem::Player,
                MenuItem::Quit,
            ]
        } else {
            vec![MenuItem::Play, MenuItem::Quit]
        }
    }

    pub fn menu_index(&self) -> usize {
        self.menu_index
    }

    pub fn profiles(&self) -> &ProfileStore {
        &self.profiles
    }

    /// The players screen's entries, top to bottom.
    pub fn players_items(&self) -> Vec<PlayersItem> {
        let mut items: Vec<PlayersItem> = (0..self.profiles.players().len())
            .map(PlayersItem::Select)
            .collect();
        items.push(PlayersItem::Add);
        items.push(PlayersItem::Recover);
        if self.profiles.current().is_some() {
            items.push(PlayersItem::NewCode);
        }
        items.push(PlayersItem::Back);
        items
    }

    pub fn players_index(&self) -> usize {
        self.players_index
    }

    /// The date of the daily run in progress or just finished; `None` for a
    /// local run.
    pub fn ranked_date(&self) -> Option<&str> {
        self.ranked_date.as_deref()
    }

    pub fn submission(&self) -> &Submission {
        &self.submission
    }

    pub fn name_input(&self) -> &str {
        &self.name_input
    }

    pub fn code_input(&self) -> &str {
        &self.code_input
    }

    pub fn recover_field(&self) -> usize {
        self.recover_field
    }

    pub fn form_error(&self) -> Option<&str> {
        self.form_error.as_deref()
    }

    pub fn busy(&self) -> bool {
        self.busy
    }

    /// The recovery code on show, as (name, code).
    pub fn shown_code(&self) -> Option<(&str, &str)> {
        self.shown_code
            .as_ref()
            .map(|(name, code)| (name.as_str(), code.as_str()))
    }

    pub fn board(&self) -> &BoardView {
        &self.board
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
            Screen::Title => self.on_title_key(key.code),
            Screen::Playing => self.on_game_key(key),
            // Letters do nothing on the two screens below: a key meant for an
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
                    KeyCode::Enter => self.play_again(),
                    KeyCode::Tab => self.go_to_title(),
                    KeyCode::Esc => self.quit = true,
                    _ => {}
                }
            }
            Screen::Connecting => {
                if key.code == KeyCode::Esc {
                    self.go_to_title();
                }
            }
            Screen::NameEntry => self.on_name_key(key),
            Screen::Recover => self.on_recover_key(key),
            Screen::ShowCode => {
                if matches!(key.code, KeyCode::Enter | KeyCode::Esc) {
                    self.shown_code = None;
                    self.proceed();
                }
            }
            Screen::Players => self.on_players_key(key.code),
            Screen::Leaderboard => match key.code {
                KeyCode::Esc => self.go_to_title(),
                KeyCode::Left | KeyCode::Right | KeyCode::Tab => {
                    self.board.board = match self.board.board {
                        Board::Daily => Board::AllTime,
                        Board::AllTime => Board::Daily,
                    };
                    if self.board.shown().is_none() {
                        self.fetch_board();
                    }
                }
                KeyCode::Enter => self.fetch_board(),
                _ => {}
            },
        }
    }

    fn on_title_key(&mut self, code: KeyCode) {
        let menu = self.menu();
        match code {
            KeyCode::Up => self.menu_index = step(self.menu_index, menu.len(), false),
            KeyCode::Down => self.menu_index = step(self.menu_index, menu.len(), true),
            KeyCode::Esc | KeyCode::Char('q' | 'Q') => self.quit = true,
            KeyCode::Enter | KeyCode::Char(' ') => match menu.get(self.menu_index) {
                Some(MenuItem::Play) => {
                    self.notice = None;
                    self.start_local_run();
                }
                Some(MenuItem::Daily) => {
                    self.notice = None;
                    self.begin_daily();
                }
                Some(MenuItem::Leaderboard) => {
                    self.notice = None;
                    self.open_leaderboard();
                }
                Some(MenuItem::Player) => self.open_players(),
                Some(MenuItem::Quit) => self.quit = true,
                None => {}
            },
            _ => {}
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

    fn on_name_key(&mut self, key: KeyEvent) {
        if self.busy {
            return;
        }
        match key.code {
            KeyCode::Esc => self.leave_form(),
            KeyCode::Tab => {
                // "I already have this name": keep what was typed.
                self.form_error = None;
                self.code_input.clear();
                self.recover_field = if self.name_input.is_empty() { 0 } else { 1 };
                self.screen = Screen::Recover;
            }
            KeyCode::Backspace => {
                self.name_input.pop();
                self.form_error = None;
            }
            KeyCode::Char(c) if is_name_char(c) && self.name_input.len() < MAX_NAME_LENGTH => {
                self.name_input.push(c);
                self.form_error = None;
            }
            KeyCode::Enter => {
                if self.name_input.len() < MIN_NAME_LENGTH {
                    self.form_error = Some(format!(
                        "names are {MIN_NAME_LENGTH} to {MAX_NAME_LENGTH} characters"
                    ));
                    return;
                }
                let name = self.name_input.clone();
                self.send_form(move |api| Reply::Registered(api.register(&name)));
            }
            _ => {}
        }
    }

    fn on_recover_key(&mut self, key: KeyEvent) {
        if self.busy {
            return;
        }
        match key.code {
            KeyCode::Esc => self.leave_form(),
            KeyCode::Tab | KeyCode::Up | KeyCode::Down => {
                self.recover_field = 1 - self.recover_field.min(1);
            }
            KeyCode::Backspace => {
                if self.recover_field == 0 {
                    self.name_input.pop();
                } else {
                    self.code_input.pop();
                }
                self.form_error = None;
            }
            KeyCode::Char(c) => {
                if self.recover_field == 0 {
                    if is_name_char(c) && self.name_input.len() < MAX_NAME_LENGTH {
                        self.name_input.push(c);
                    }
                } else if (c.is_ascii_alphanumeric() || c == '-' || c == ' ')
                    && self.code_input.len() < MAX_CODE_LENGTH
                {
                    self.code_input.push(c.to_ascii_uppercase());
                }
                self.form_error = None;
            }
            KeyCode::Enter => {
                if self.recover_field == 0 {
                    self.recover_field = 1;
                    return;
                }
                if self.name_input.len() < MIN_NAME_LENGTH || self.code_input.trim().is_empty() {
                    self.form_error = Some("enter the name and its recovery code".to_string());
                    return;
                }
                let name = self.name_input.clone();
                let code = self.code_input.clone();
                self.send_form(move |api| Reply::Recovered(api.recover(&name, &code)));
            }
            _ => {}
        }
    }

    fn on_players_key(&mut self, code: KeyCode) {
        if self.busy {
            return;
        }
        let items = self.players_items();
        match code {
            KeyCode::Up => self.players_index = step(self.players_index, items.len(), false),
            KeyCode::Down => self.players_index = step(self.players_index, items.len(), true),
            KeyCode::Esc => self.go_to_title(),
            KeyCode::Enter => match items.get(self.players_index) {
                Some(PlayersItem::Select(index)) => {
                    self.form_error = None;
                    if let Some(name) = self.profiles.players().get(*index).map(|p| p.name.clone())
                        && let Err(error) = self.profiles.select(&name)
                    {
                        self.form_error = Some(error);
                    }
                    // A different player has a different place on the boards.
                    self.board = BoardView::new();
                }
                Some(PlayersItem::Add) => self.open_name_entry(Next::Players),
                Some(PlayersItem::Recover) => {
                    self.open_name_entry(Next::Players);
                    self.screen = Screen::Recover;
                }
                Some(PlayersItem::NewCode) => {
                    if let Some(key) = self.profiles.current().map(|p| p.key.clone()) {
                        self.next = Next::Players;
                        self.send_form(move |api| Reply::NewCode(api.new_recovery_code(&key)));
                    }
                }
                Some(PlayersItem::Back) => self.go_to_title(),
                None => {}
            },
            _ => {}
        }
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
        // The network does not stop for a pause.
        self.step_online(dt);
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

    // ----- runs --------------------------------------------------------------

    fn reset_run_state(&mut self) {
        self.floaters.clear();
        self.banner = None;
        self.hit_flash = 0.0;
        self.mistake_flash = 0.0;
        self.last_rank = None;
        self.submission = Submission::NotRanked;
        self.pending_replay = None;
        self.submit_attempts = 0;
        self.submit_retry_in = 0.0;
    }

    fn start_local_run(&mut self) {
        self.game = Game::new(self.bank.clone(), self.next_seed);
        self.next_seed = self.next_seed.wrapping_add(1);
        self.ranked_date = None;
        self.reset_run_state();
        self.screen = Screen::Playing;
    }

    fn start_ranked_run(&mut self, date: String, seed: u64) {
        self.game = Game::new(self.ranked_bank.clone(), seed);
        self.ranked_date = Some(date);
        self.reset_run_state();
        self.screen = Screen::Playing;
    }

    /// Enter on the end screen: the same kind of run again.
    fn play_again(&mut self) {
        if self.ranked_date.is_some() {
            self.begin_daily();
        } else {
            self.start_local_run();
        }
    }

    fn go_to_title(&mut self) {
        self.busy = false;
        self.form_error = None;
        self.screen = Screen::Title;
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

        if let Some(date) = self.ranked_date.clone() {
            match self.game.replay() {
                Some(replay) => {
                    self.pending_replay = Some((date, replay.encode()));
                    self.submit_attempts = 0;
                    self.send_submission();
                }
                None => {
                    self.submission =
                        Submission::Failed("this run was too long to submit".to_string());
                }
            }
        }
    }

    // ----- online --------------------------------------------------------------

    fn request(&self, job: impl FnOnce(&dyn crate::online::Api) -> Reply + Send + 'static) {
        if let Some(online) = &self.online {
            online.request(job);
        }
    }

    /// Sends a request on behalf of a form and locks the form until it
    /// answers.
    fn send_form(&mut self, job: impl FnOnce(&dyn crate::online::Api) -> Reply + Send + 'static) {
        self.form_error = None;
        self.busy = true;
        self.request(job);
    }

    fn begin_daily(&mut self) {
        if self.online.is_none() {
            return;
        }
        if self.profiles.current().is_none() {
            self.open_name_entry(Next::Daily);
            return;
        }
        self.screen = Screen::Connecting;
        self.request(|api| Reply::Daily(api.daily()));
    }

    fn open_leaderboard(&mut self) {
        if self.online.is_none() {
            return;
        }
        self.screen = Screen::Leaderboard;
        self.board.board = Board::Daily;
        self.fetch_board();
    }

    fn fetch_board(&mut self) {
        let board = self.board.board;
        let name = self.profiles.current().map(|p| p.name.clone());
        self.board.loading = true;
        self.request(move |api| Reply::Top(board, api.top(board, name.as_deref())));
    }

    fn open_players(&mut self) {
        self.form_error = None;
        self.busy = false;
        self.players_index = 0;
        self.screen = Screen::Players;
    }

    fn open_name_entry(&mut self, next: Next) {
        self.next = next;
        self.name_input.clear();
        self.code_input.clear();
        self.recover_field = 0;
        self.form_error = None;
        self.busy = false;
        self.screen = Screen::NameEntry;
    }

    /// Esc on a name form: back to wherever it was opened from.
    fn leave_form(&mut self) {
        self.form_error = None;
        match self.next {
            Next::Players => self.open_players(),
            _ => self.go_to_title(),
        }
    }

    /// Carries on with whatever needed a name.
    fn proceed(&mut self) {
        self.busy = false;
        self.form_error = None;
        match std::mem::replace(&mut self.next, Next::Title) {
            Next::Daily => self.begin_daily(),
            Next::Players => self.open_players(),
            Next::Title => self.go_to_title(),
        }
    }

    fn send_submission(&mut self) {
        let Some((date, replay)) = self.pending_replay.clone() else {
            return;
        };
        let Some(key) = self.profiles.current().map(|p| p.key.clone()) else {
            self.submission = Submission::Failed("no player is signed in".to_string());
            return;
        };
        self.submission = Submission::Sending;
        self.submit_attempts += 1;
        self.request(move |api| Reply::Submitted(api.submit(&key, &date, &replay)));
    }

    fn step_online(&mut self, dt: f32) {
        if self.submit_retry_in > 0.0 {
            self.submit_retry_in -= dt;
            if self.submit_retry_in <= 0.0 {
                self.send_submission();
            }
        }
        // Handling one reply can send the next request (a name is accepted,
        // so the daily run is asked for). Go round a few times so a chain of
        // quick answers is dealt with in one frame.
        for _ in 0..4 {
            let replies = match &self.online {
                Some(online) => online.poll(),
                None => return,
            };
            if replies.is_empty() {
                return;
            }
            for reply in replies {
                self.on_reply(reply);
            }
        }
    }

    fn on_reply(&mut self, reply: Reply) {
        match reply {
            Reply::Daily(result) => {
                // The player may have backed out while it was in flight.
                if self.screen != Screen::Connecting {
                    return;
                }
                match result {
                    Ok(daily) if daily.rules_version != RULES_VERSION => {
                        self.notice = Some(
                            "This version of the game is out of date. Update to play the daily run."
                                .to_string(),
                        );
                        self.go_to_title();
                    }
                    Ok(daily) => match daily.seed.parse::<u64>() {
                        Ok(seed) => self.start_ranked_run(daily.date, seed),
                        Err(_) => {
                            self.notice = Some(ApiError::Protocol("bad seed".into()).to_string());
                            self.go_to_title();
                        }
                    },
                    Err(error) => {
                        self.notice =
                            Some(format!("{}. You can still Play offline.", sentence(&error)));
                        self.go_to_title();
                    }
                }
            }
            Reply::Registered(result) => {
                if self.screen != Screen::NameEntry {
                    return;
                }
                self.busy = false;
                match result {
                    Ok(registered) => {
                        self.remember(Profile {
                            name: registered.name.clone(),
                            key: registered.key,
                        });
                        self.shown_code = Some((registered.name, registered.recovery_code));
                        self.screen = Screen::ShowCode;
                    }
                    Err(error) => self.form_error = Some(sentence(&error)),
                }
            }
            Reply::Recovered(result) => {
                if self.screen != Screen::Recover {
                    return;
                }
                self.busy = false;
                match result {
                    Ok(recovered) => {
                        self.remember(Profile {
                            name: recovered.name,
                            key: recovered.key,
                        });
                        self.proceed();
                    }
                    Err(error) => self.form_error = Some(sentence(&error)),
                }
            }
            Reply::NewCode(result) => {
                if self.screen != Screen::Players {
                    return;
                }
                self.busy = false;
                match result {
                    Ok(new_code) => {
                        self.shown_code = Some((new_code.name, new_code.recovery_code));
                        self.screen = Screen::ShowCode;
                    }
                    Err(error) => self.form_error = Some(self.explain_key_error(&error)),
                }
            }
            Reply::Submitted(result) => {
                if self.submission != Submission::Sending {
                    return;
                }
                match result {
                    Ok(submitted) => {
                        self.pending_replay = None;
                        self.submission = Submission::Accepted(submitted);
                        // The boards have changed; fetch them afresh next time.
                        self.board = BoardView::new();
                    }
                    Err(error)
                        if error.is_temporary() && self.submit_attempts < SUBMIT_ATTEMPTS =>
                    {
                        self.submit_retry_in = SUBMIT_RETRY_DELAY;
                    }
                    Err(error) => {
                        self.pending_replay = None;
                        self.submission = Submission::Failed(self.explain_key_error(&error));
                    }
                }
            }
            Reply::Top(board, result) => {
                let result = result.map_err(|error| sentence(&error));
                match board {
                    Board::Daily => self.board.daily = Some(result),
                    Board::AllTime => self.board.all_time = Some(result),
                }
                if board == self.board.board {
                    self.board.loading = false;
                }
            }
        }
    }

    /// Saves a profile, selecting it. A failure to write the file is worth a
    /// notice but does not undo the sign-in for this session.
    fn remember(&mut self, profile: Profile) {
        if let Err(error) = self.profiles.add(profile) {
            self.notice = Some(error);
        }
        self.board = BoardView::new();
    }

    /// An error message, with the one case that needs explaining spelled out.
    fn explain_key_error(&self, error: &ApiError) -> String {
        if error.is("unknown_key") {
            let name = self
                .profiles
                .current()
                .map_or("that name", |p| p.name.as_str());
            format!(
                "This computer is no longer signed in as {name}. Use its recovery code under Player."
            )
        } else {
            sentence(error)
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

fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// An error as a sentence starting with a capital.
fn sentence(error: &ApiError) -> String {
    let text = error.to_string();
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => text,
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! A stand-in server for tests. It keeps names and scores in memory and,
    //! like the real one, scores a run by replaying it with the core.

    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use typeslayer_core::balance::{RULES_VERSION, TICKS_PER_SECOND};
    use typeslayer_core::{Replay, WordBank, replay};

    use crate::online::{
        Api, ApiError, Board, Daily, NewCode, Recovered, Registered, Submitted, Top, TopEntry,
    };

    pub const DATE: &str = "2026-11-29";
    pub const SEED: u64 = 7;

    #[derive(Default)]
    pub struct State {
        /// lower-case name -> (display name, key, recovery code)
        pub players: HashMap<String, (String, String, String)>,
        /// lower-case name -> best entry for the day
        pub scores: HashMap<String, TopEntry>,
        pub offline: bool,
        /// Fail this many submissions with a network error first.
        pub flaky_submits: u32,
        pub rules_version: u32,
        pub calls: Vec<String>,
    }

    #[derive(Clone)]
    pub struct FakeApi(pub Arc<Mutex<State>>);

    impl FakeApi {
        pub fn new() -> Self {
            Self(Arc::new(Mutex::new(State {
                rules_version: RULES_VERSION,
                ..State::default()
            })))
        }

        pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
            self.0.lock().expect("fake server state")
        }

        fn begin(&self, call: &str) -> Result<std::sync::MutexGuard<'_, State>, ApiError> {
            let mut state = self.state();
            state.calls.push(call.to_string());
            if state.offline {
                return Err(ApiError::Offline("unplugged".into()));
            }
            Ok(state)
        }
    }

    fn refused(code: &str, message: &str) -> ApiError {
        ApiError::Refused {
            code: code.into(),
            message: message.into(),
        }
    }

    impl Api for FakeApi {
        fn daily(&self) -> Result<Daily, ApiError> {
            let state = self.begin("daily")?;
            Ok(Daily {
                date: DATE.into(),
                seed: SEED.to_string(),
                rules_version: state.rules_version,
            })
        }

        fn register(&self, name: &str) -> Result<Registered, ApiError> {
            let mut state = self.begin("register")?;
            let id = name.to_ascii_lowercase();
            if state.players.contains_key(&id) {
                return Err(refused("name_taken", "that name is already taken"));
            }
            let key = format!("key-{id}-{}", state.calls.len());
            let code = format!("CODE-{}", id.to_ascii_uppercase());
            state
                .players
                .insert(id, (name.to_string(), key.clone(), code.clone()));
            Ok(Registered {
                name: name.to_string(),
                key,
                recovery_code: code,
            })
        }

        fn recover(&self, name: &str, recovery_code: &str) -> Result<Recovered, ApiError> {
            let mut state = self.begin("recover")?;
            let id = name.to_ascii_lowercase();
            let calls = state.calls.len();
            match state.players.get_mut(&id) {
                Some((display, key, code)) if code == recovery_code => {
                    *key = format!("key-{id}-{calls}");
                    Ok(Recovered {
                        name: display.clone(),
                        key: key.clone(),
                    })
                }
                _ => Err(refused(
                    "bad_recovery",
                    "that name and recovery code do not match",
                )),
            }
        }

        fn new_recovery_code(&self, key: &str) -> Result<NewCode, ApiError> {
            let mut state = self.begin("recovery-code")?;
            let calls = state.calls.len();
            for (display, stored_key, code) in state.players.values_mut() {
                if stored_key == key {
                    *code = format!("FRESH-{calls}");
                    return Ok(NewCode {
                        name: display.clone(),
                        recovery_code: code.clone(),
                    });
                }
            }
            Err(refused(
                "unknown_key",
                "this computer is not signed in to a name",
            ))
        }

        fn submit(&self, key: &str, date: &str, replay_text: &str) -> Result<Submitted, ApiError> {
            let mut state = self.begin("submit")?;
            if state.flaky_submits > 0 {
                state.flaky_submits -= 1;
                return Err(ApiError::Offline("dropped".into()));
            }
            let Some((id, display)) = state
                .players
                .iter()
                .find(|(_, (_, stored, _))| stored == key)
                .map(|(id, (display, _, _))| (id.clone(), display.clone()))
            else {
                return Err(refused(
                    "unknown_key",
                    "this computer is not signed in to a name",
                ));
            };
            let bank = WordBank::builtin().expect("built-in word list");
            let decoded =
                Replay::decode(replay_text).map_err(|e| refused("rejected", &e.to_string()))?;
            let verified =
                replay::verify(&bank, &decoded).map_err(|e| refused("rejected", &e.to_string()))?;
            if decoded.seed != SEED || date != DATE {
                return Err(refused("rejected", "that replay is not of the daily run"));
            }
            let entry = TopEntry {
                rank: 0,
                name: display.clone(),
                score: verified.stats.score,
                level: verified.level,
                seconds: decoded.ticks / TICKS_PER_SECOND,
                wpm: verified.stats.wpm().round() as u32,
                accuracy: (verified.stats.accuracy() * 100.0).round() as u32,
                date: date.to_string(),
            };
            let improved = state
                .scores
                .get(&id)
                .is_none_or(|old| old.score < entry.score);
            if improved {
                state.scores.insert(id.clone(), entry.clone());
            }
            let best = state.scores.get(&id).map_or(0, |e| e.score);
            let rank = 1 + state.scores.values().filter(|e| e.score > best).count() as u32;
            Ok(Submitted {
                name: display,
                date: date.to_string(),
                score: entry.score,
                level: entry.level,
                seconds: entry.seconds,
                improved,
                best,
                rank,
                all_time_best: best,
            })
        }

        fn top(&self, board: Board, name: Option<&str>) -> Result<Top, ApiError> {
            let state = self.begin(match board {
                Board::Daily => "top daily",
                Board::AllTime => "top alltime",
            })?;
            let mut entries: Vec<TopEntry> = state.scores.values().cloned().collect();
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.score));
            for (index, entry) in entries.iter_mut().enumerate() {
                entry.rank = index as u32 + 1;
            }
            let me = name.and_then(|name| {
                entries
                    .iter()
                    .find(|e| e.name.eq_ignore_ascii_case(name))
                    .cloned()
            });
            Ok(Top { entries, me })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::testing::{DATE, FakeApi, SEED};
    use super::*;
    use crate::online::Api;

    fn bank() -> WordBank {
        WordBank::builtin().expect("built-in word list")
    }

    fn app() -> App {
        App::new(
            bank(),
            7,
            ScoreStore::in_memory(),
            OnlineSetup::offline(bank()),
        )
    }

    /// An app talking to a fake server, with replies arriving at once.
    fn online_app() -> (App, FakeApi) {
        let api = FakeApi::new();
        let setup = OnlineSetup {
            online: Some(Online::inline(Arc::new(api.clone()))),
            profiles: ProfileStore::in_memory(),
            ranked_bank: bank(),
        };
        (App::new(bank(), 7, ScoreStore::in_memory(), setup), api)
    }

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
        // Let any reply that key provoked be handled, as the next frame would.
        app.tick(0.001);
    }

    fn type_text(app: &mut App, text: &str) {
        for c in text.chars() {
            press(app, KeyCode::Char(c));
        }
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

    /// Moves the title selection to `item` and activates it.
    fn choose(app: &mut App, item: MenuItem) {
        assert_eq!(app.screen(), Screen::Title);
        let position = app
            .menu()
            .iter()
            .position(|entry| *entry == item)
            .expect("menu item");
        while app.menu_index() != position {
            press(app, KeyCode::Down);
        }
        press(app, KeyCode::Enter);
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
                    app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
                }
                true
            }
            None => false,
        }
    }

    /// Plays a few seconds properly, then lets the run end.
    fn play_a_short_run(app: &mut App) {
        assert_eq!(app.screen(), Screen::Playing);
        for frame in 0..(30 * 20) {
            app.tick(1.0 / 30.0);
            if frame % 20 == 0 {
                kill_one(app);
            }
        }
        run_until_over(app);
        run(app, 1.0);
    }

    // ----- local play ------------------------------------------------------

    #[test]
    fn title_starts_a_run_or_quits() {
        let mut a = app();
        assert_eq!(a.screen(), Screen::Title);
        assert_eq!(a.menu(), [MenuItem::Play, MenuItem::Quit]);
        press(&mut a, KeyCode::Char('x'));
        assert_eq!(a.screen(), Screen::Title);
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::Playing);
        assert_eq!(a.game().seed(), 7);
        assert_eq!(a.ranked_date(), None);

        let mut b = app();
        press(&mut b, KeyCode::Esc);
        assert!(b.should_quit());

        let mut c = app();
        press(&mut c, KeyCode::Up);
        assert_eq!(c.menu().get(c.menu_index()), Some(&MenuItem::Quit), "wraps");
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
        a.tick(0.001);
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
        assert_eq!(a.submission(), &Submission::NotRanked);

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

    // ----- online ----------------------------------------------------------

    #[test]
    fn the_online_menu_has_the_leaderboard_entries() {
        let (a, _) = online_app();
        assert_eq!(
            a.menu(),
            [
                MenuItem::Play,
                MenuItem::Daily,
                MenuItem::Leaderboard,
                MenuItem::Player,
                MenuItem::Quit
            ]
        );
        assert!(a.online_enabled());
    }

    #[test]
    fn the_first_daily_run_asks_for_a_name_shows_the_code_then_plays() {
        let (mut a, api) = online_app();
        choose(&mut a, MenuItem::Daily);
        assert_eq!(a.screen(), Screen::NameEntry);

        // Too short, and characters that are not allowed are not typed.
        type_text(&mut a, "V!");
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.name_input(), "V");
        assert!(a.form_error().is_some());
        assert_eq!(a.screen(), Screen::NameEntry);

        type_text(&mut a, "lad");
        assert_eq!(a.form_error(), None, "typing clears the error");
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::ShowCode);
        assert_eq!(a.shown_code(), Some(("Vlad", "CODE-VLAD")));
        assert_eq!(
            a.profiles().current().map(|p| p.name.as_str()),
            Some("Vlad")
        );

        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::Playing, "carries on to the daily run");
        assert_eq!(a.game().seed(), SEED);
        assert_eq!(a.ranked_date(), Some(DATE));
        assert_eq!(api.state().calls, ["register", "daily"]);
    }

    #[test]
    fn a_taken_name_is_reported_and_can_be_changed() {
        let (mut a, api) = online_app();
        api.register("vlad").expect("fake register");
        choose(&mut a, MenuItem::Daily);
        type_text(&mut a, "VLAD");
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::NameEntry);
        assert_eq!(a.form_error(), Some("That name is already taken"));
        assert!(!a.busy());

        for _ in 0..4 {
            press(&mut a, KeyCode::Backspace);
        }
        type_text(&mut a, "Ana_2");
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::ShowCode);
        press(&mut a, KeyCode::Esc);
        assert_eq!(a.screen(), Screen::Playing);
    }

    #[test]
    fn names_stop_at_the_length_limit() {
        let (mut a, _) = online_app();
        choose(&mut a, MenuItem::Daily);
        type_text(&mut a, &"a".repeat(40));
        assert_eq!(a.name_input().len(), MAX_NAME_LENGTH);
    }

    #[test]
    fn a_daily_run_is_submitted_and_ranked_by_the_server() {
        let (mut a, api) = online_app();
        choose(&mut a, MenuItem::Daily);
        type_text(&mut a, "Vlad");
        press(&mut a, KeyCode::Enter);
        press(&mut a, KeyCode::Enter);
        play_a_short_run(&mut a);

        let Submission::Accepted(submitted) = a.submission().clone() else {
            panic!("not accepted: {:?}", a.submission());
        };
        // The server replayed the run and arrived at the same score.
        assert_eq!(submitted.score, a.game().stats().score);
        assert!(submitted.score > 0);
        assert_eq!(submitted.level, a.game().level());
        assert_eq!((submitted.rank, submitted.improved), (1, true));
        assert_eq!(submitted.name, "Vlad");
        assert_eq!(api.state().scores.len(), 1);
        // It also went into the local table.
        assert_eq!(a.last_rank(), Some(0));

        // Enter plays the daily run again, not a random one.
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::Playing);
        assert_eq!(a.game().seed(), SEED);
        assert_eq!(a.submission(), &Submission::NotRanked);
    }

    #[test]
    fn a_local_run_is_never_submitted() {
        let (mut a, api) = online_app();
        choose(&mut a, MenuItem::Play);
        play_a_short_run(&mut a);
        assert_eq!(a.submission(), &Submission::NotRanked);
        assert!(api.state().calls.is_empty());
    }

    #[test]
    fn a_dropped_submission_is_retried() {
        let (mut a, api) = online_app();
        choose(&mut a, MenuItem::Daily);
        type_text(&mut a, "Vlad");
        press(&mut a, KeyCode::Enter);
        press(&mut a, KeyCode::Enter);
        api.state().flaky_submits = 2;
        for frame in 0..(30 * 20) {
            a.tick(1.0 / 30.0);
            if frame % 20 == 0 {
                kill_one(&mut a);
            }
        }
        run_until_over(&mut a);
        assert_eq!(a.submission(), &Submission::Sending, "first try dropped");
        run(&mut a, SUBMIT_RETRY_DELAY * 2.0 + 1.0);
        assert!(matches!(a.submission(), Submission::Accepted(_)));
        let submits = api.state().calls.iter().filter(|c| *c == "submit").count();
        assert_eq!(submits, 3);
    }

    #[test]
    fn a_submission_that_keeps_failing_gives_up_with_a_message() {
        let (mut a, api) = online_app();
        choose(&mut a, MenuItem::Daily);
        type_text(&mut a, "Vlad");
        press(&mut a, KeyCode::Enter);
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        kill_one(&mut a);
        api.state().offline = true;
        run_until_over(&mut a);
        run(&mut a, SUBMIT_RETRY_DELAY * 4.0);
        assert_eq!(
            a.submission(),
            &Submission::Failed("Could not reach the leaderboard".to_string())
        );
        let submits = api.state().calls.iter().filter(|c| *c == "submit").count();
        assert_eq!(submits, SUBMIT_ATTEMPTS as usize);
        // The run still counts locally.
        assert_eq!(a.scores().board().entries().len(), 1);
    }

    #[test]
    fn a_revoked_key_is_explained() {
        let (mut a, api) = online_app();
        choose(&mut a, MenuItem::Daily);
        type_text(&mut a, "Vlad");
        press(&mut a, KeyCode::Enter);
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        kill_one(&mut a);
        // Someone signed in elsewhere enough times to push this key out.
        api.state().players.get_mut("vlad").expect("vlad").1 = "another-key".into();
        run_until_over(&mut a);
        run(&mut a, 0.2);
        let Submission::Failed(message) = a.submission() else {
            panic!("expected a failure");
        };
        assert!(message.contains("no longer signed in as Vlad"), "{message}");
    }

    #[test]
    fn being_offline_falls_back_to_the_title_with_a_notice() {
        let (mut a, api) = online_app();
        api.register("Vlad").expect("fake register");
        a.remember(Profile {
            name: "Vlad".into(),
            key: "whatever".into(),
        });
        api.state().offline = true;
        choose(&mut a, MenuItem::Daily);
        assert_eq!(a.screen(), Screen::Title);
        assert_eq!(
            a.notice(),
            Some("Could not reach the leaderboard. You can still Play offline.")
        );
        // Local play still works and clears the notice.
        choose(&mut a, MenuItem::Play);
        assert_eq!(a.screen(), Screen::Playing);
        assert_eq!(a.notice(), None);
    }

    #[test]
    fn an_out_of_date_game_is_told_to_update() {
        let (mut a, api) = online_app();
        a.remember(Profile {
            name: "Vlad".into(),
            key: "k".into(),
        });
        api.state().rules_version = RULES_VERSION + 1;
        choose(&mut a, MenuItem::Daily);
        assert_eq!(a.screen(), Screen::Title);
        assert!(a.notice().is_some_and(|n| n.contains("out of date")));
    }

    #[test]
    fn backing_out_while_connecting_ignores_the_late_answer() {
        let api = FakeApi::new();
        // Not inline: the reply is only seen when polled.
        let setup = OnlineSetup {
            online: Some(Online::new(Arc::new(api.clone()))),
            profiles: ProfileStore::in_memory(),
            ranked_bank: bank(),
        };
        let mut a = App::new(bank(), 7, ScoreStore::in_memory(), setup);
        a.remember(Profile {
            name: "Vlad".into(),
            key: "k".into(),
        });
        a.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.screen(), Screen::Connecting);
        a.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(a.screen(), Screen::Title);
        std::thread::sleep(std::time::Duration::from_millis(100));
        run(&mut a, 0.5);
        assert_eq!(a.screen(), Screen::Title, "the late reply starts nothing");
    }

    #[test]
    fn the_leaderboard_shows_both_boards_and_the_players_own_place() {
        let (mut a, api) = online_app();
        // Someone else is already on the board.
        choose(&mut a, MenuItem::Daily);
        type_text(&mut a, "Vlad");
        press(&mut a, KeyCode::Enter);
        press(&mut a, KeyCode::Enter);
        play_a_short_run(&mut a);
        press(&mut a, KeyCode::Tab);

        choose(&mut a, MenuItem::Leaderboard);
        assert_eq!(a.screen(), Screen::Leaderboard);
        assert_eq!(a.board().board, Board::Daily);
        let Some(Ok(top)) = a.board().shown() else {
            panic!("no board: {:?}", a.board());
        };
        assert_eq!(top.entries.len(), 1);
        assert_eq!(top.me.as_ref().map(|me| me.rank), Some(1));
        assert!(!a.board().loading);

        press(&mut a, KeyCode::Right);
        assert_eq!(a.board().board, Board::AllTime);
        assert!(matches!(a.board().shown(), Some(Ok(_))));
        // Going back does not fetch again; Enter does.
        let calls = api.state().calls.len();
        press(&mut a, KeyCode::Left);
        assert_eq!(api.state().calls.len(), calls);
        press(&mut a, KeyCode::Enter);
        assert_eq!(api.state().calls.len(), calls + 1);

        press(&mut a, KeyCode::Esc);
        assert_eq!(a.screen(), Screen::Title);
    }

    #[test]
    fn the_leaderboard_reports_being_offline() {
        let (mut a, api) = online_app();
        api.state().offline = true;
        choose(&mut a, MenuItem::Leaderboard);
        assert_eq!(
            a.board().shown(),
            Some(&Err("Could not reach the leaderboard".to_string()))
        );
    }

    #[test]
    fn several_players_can_share_a_computer() {
        let (mut a, _) = online_app();
        choose(&mut a, MenuItem::Player);
        assert_eq!(a.screen(), Screen::Players);
        assert_eq!(
            a.players_items(),
            [PlayersItem::Add, PlayersItem::Recover, PlayersItem::Back]
        );

        // Add two names.
        for name in ["Vlad", "Ana"] {
            let add = a
                .players_items()
                .iter()
                .position(|item| *item == PlayersItem::Add)
                .expect("add item");
            while a.players_index() != add {
                press(&mut a, KeyCode::Down);
            }
            press(&mut a, KeyCode::Enter);
            assert_eq!(a.screen(), Screen::NameEntry);
            type_text(&mut a, name);
            press(&mut a, KeyCode::Enter);
            assert_eq!(a.screen(), Screen::ShowCode);
            press(&mut a, KeyCode::Enter);
            assert_eq!(a.screen(), Screen::Players, "back where it started");
        }
        assert_eq!(a.profiles().players().len(), 2);
        assert_eq!(a.profiles().current().map(|p| p.name.as_str()), Some("Ana"));
        assert_eq!(
            a.players_items(),
            [
                PlayersItem::Select(0),
                PlayersItem::Select(1),
                PlayersItem::Add,
                PlayersItem::Recover,
                PlayersItem::NewCode,
                PlayersItem::Back
            ]
        );

        // Switch back to the first.
        while a.players_index() != 0 {
            press(&mut a, KeyCode::Up);
        }
        press(&mut a, KeyCode::Enter);
        assert_eq!(
            a.profiles().current().map(|p| p.name.as_str()),
            Some("Vlad")
        );
        press(&mut a, KeyCode::Esc);
        assert_eq!(a.screen(), Screen::Title);
    }

    #[test]
    fn a_name_moves_to_another_computer_with_its_recovery_code() {
        // "Computer one" registers the name.
        let api = FakeApi::new();
        let registered = api.register("Vlad").expect("fake register");

        // "Computer two" has no profiles yet.
        let setup = OnlineSetup {
            online: Some(Online::inline(Arc::new(api.clone()))),
            profiles: ProfileStore::in_memory(),
            ranked_bank: bank(),
        };
        let mut a = App::new(bank(), 7, ScoreStore::in_memory(), setup);
        choose(&mut a, MenuItem::Daily);
        assert_eq!(a.screen(), Screen::NameEntry);
        type_text(&mut a, "vlad");
        press(&mut a, KeyCode::Tab);
        assert_eq!(a.screen(), Screen::Recover);
        assert_eq!(a.recover_field(), 1, "the name is kept; the code is next");

        type_text(&mut a, "wrong-code");
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::Recover);
        assert_eq!(
            a.form_error(),
            Some("That name and recovery code do not match")
        );

        for _ in 0.."wrong-code".len() {
            press(&mut a, KeyCode::Backspace);
        }
        type_text(&mut a, &registered.recovery_code.to_lowercase());
        assert_eq!(
            a.code_input(),
            registered.recovery_code,
            "typed in upper case"
        );
        press(&mut a, KeyCode::Enter);
        assert_eq!(
            a.screen(),
            Screen::Playing,
            "signed in and on to the daily run"
        );
        assert_eq!(
            a.profiles().current().map(|p| p.name.as_str()),
            Some("Vlad")
        );
    }

    #[test]
    fn a_fresh_recovery_code_can_be_requested() {
        let (mut a, _) = online_app();
        choose(&mut a, MenuItem::Daily);
        type_text(&mut a, "Vlad");
        press(&mut a, KeyCode::Enter);
        press(&mut a, KeyCode::Enter);
        press(&mut a, KeyCode::Esc);
        press(&mut a, KeyCode::Esc);
        // That quit the paused run's app; start over with the same profile.
        assert!(a.should_quit());

        let (mut b, api) = online_app();
        let registered = api.register("Vlad").expect("fake register");
        b.remember(Profile {
            name: registered.name,
            key: registered.key,
        });
        choose(&mut b, MenuItem::Player);
        let item = b
            .players_items()
            .iter()
            .position(|i| *i == PlayersItem::NewCode)
            .expect("new code item");
        while b.players_index() != item {
            press(&mut b, KeyCode::Down);
        }
        press(&mut b, KeyCode::Enter);
        assert_eq!(b.screen(), Screen::ShowCode);
        let (name, code) = b.shown_code().expect("a code");
        assert_eq!(name, "Vlad");
        assert!(code.starts_with("FRESH-"));
        press(&mut b, KeyCode::Enter);
        assert_eq!(b.screen(), Screen::Players);
    }

    #[test]
    fn escape_leaves_the_name_forms_without_registering() {
        let (mut a, api) = online_app();
        choose(&mut a, MenuItem::Daily);
        type_text(&mut a, "Vlad");
        press(&mut a, KeyCode::Esc);
        assert_eq!(a.screen(), Screen::Title);
        assert!(!a.should_quit());
        assert!(api.state().calls.is_empty());
        assert_eq!(a.profiles().current(), None);
    }
}
