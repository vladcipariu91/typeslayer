//! Application state: which screen is showing, the current run, the online
//! conversation, and the short-lived visual effects. No drawing and no
//! terminal access happens here, so the whole thing can be driven from tests.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use typeslayer_core::{Date, EnemyKind, Game, GameEvent, Input, Phase, WordBank, ranked_seed};

use crate::online::{ApiError, Board, BoardFile, Online, Receipt, Reply};
use crate::scores::{ScoreEntry, ScoreStore};

/// Seconds the end screen ignores keys, so a key meant for the game cannot
/// dismiss it.
const END_SCREEN_LOCKOUT: f32 = 0.6;
/// How many times a submission is tried before giving up.
const SUBMIT_ATTEMPTS: u32 = 3;
/// Seconds between those tries.
const SUBMIT_RETRY_DELAY: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Title,
    Playing,
    Paused,
    GameOver,
    /// Finding out who is signed in to GitHub before a daily run.
    Connecting,
    Leaderboard,
}

/// An entry on the title screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuItem {
    /// A local run on a random seed. Not ranked.
    Play,
    /// Today's ranked run, submitted to the leaderboard.
    Daily,
    Leaderboard,
    Quit,
}

/// What became of a run's leaderboard submission.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Submission {
    /// The run was not a daily run.
    NotRanked,
    Sending,
    /// Handed in. Checking happens on GitHub and takes a minute or two.
    Accepted(Receipt),
    Failed(String),
}

/// What the leaderboard screen is showing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardView {
    pub board: Board,
    pub loading: bool,
    /// Each board once fetched: the entries, or why they could not be had.
    pub daily: Option<Result<BoardFile, String>>,
    pub all_time: Option<Result<BoardFile, String>>,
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
    pub fn shown(&self) -> Option<&Result<BoardFile, String>> {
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

/// Everything the app needs to go online. `online: None` means this launch
/// has no leaderboard; the game is then purely local.
pub struct OnlineSetup {
    pub online: Option<Online>,
    /// The word list daily runs use: always the built-in one, whatever
    /// `--words` says, because the checker uses it.
    pub ranked_bank: WordBank,
    /// Today's date in UTC. A function so the app has no clock of its own.
    pub today: Box<dyn Fn() -> Date>,
}

impl OnlineSetup {
    /// No leaderboard at all.
    pub fn offline(ranked_bank: WordBank) -> Self {
        Self {
            online: None,
            ranked_bank,
            today: Box::new(|| Date::from_days_since_epoch(0)),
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
    menu_index: usize,

    // ----- online -----
    online: Option<Online>,
    ranked_bank: WordBank,
    today: Box<dyn Fn() -> Date>,
    /// The GitHub login, once it has been asked for this session.
    login: Option<String>,
    /// The date of the daily run being played or just finished.
    ranked_date: Option<Date>,
    submission: Submission,
    /// The replay being submitted, kept for retries.
    pending_replay: Option<(Date, String)>,
    submit_attempts: u32,
    submit_retry_in: f32,
    board: BoardView,
}

impl App {
    /// `seed` is used for the first local run; each later one in the same
    /// session uses the next number up.
    pub fn new(bank: WordBank, seed: u64, scores: ScoreStore, setup: OnlineSetup) -> Self {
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
            online: setup.online,
            ranked_bank: setup.ranked_bank,
            today: setup.today,
            login: None,
            ranked_date: None,
            submission: Submission::NotRanked,
            pending_replay: None,
            submit_attempts: 0,
            submit_retry_in: 0.0,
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
                MenuItem::Quit,
            ]
        } else {
            vec![MenuItem::Play, MenuItem::Quit]
        }
    }

    pub fn menu_index(&self) -> usize {
        self.menu_index
    }

    /// The player's GitHub login, if it has been looked up this session.
    pub fn login(&self) -> Option<&str> {
        self.login.as_deref()
    }

    /// The date of the daily run in progress or just finished; `None` for a
    /// local run.
    pub fn ranked_date(&self) -> Option<Date> {
        self.ranked_date
    }

    pub fn submission(&self) -> &Submission {
        &self.submission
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
                    KeyCode::Tab => self.screen = Screen::Title,
                    KeyCode::Esc => self.quit = true,
                    _ => {}
                }
            }
            Screen::Connecting => {
                if key.code == KeyCode::Esc {
                    self.screen = Screen::Title;
                }
            }
            Screen::Leaderboard => match key.code {
                KeyCode::Esc => self.screen = Screen::Title,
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
            KeyCode::Enter | KeyCode::Char(' ') => {
                self.notice = None;
                match menu.get(self.menu_index) {
                    Some(MenuItem::Play) => self.start_local_run(),
                    Some(MenuItem::Daily) => self.begin_daily(),
                    Some(MenuItem::Leaderboard) => self.open_leaderboard(),
                    Some(MenuItem::Quit) => self.quit = true,
                    None => {}
                }
            }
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

    /// Starts today's ranked run for `login`. Each player has their own seed
    /// for the day, so a replay only counts for the player who made it.
    fn start_ranked_run(&mut self, login: &str) {
        let date = (self.today)();
        self.game = Game::new(self.ranked_bank.clone(), ranked_seed(date, login));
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

        if let Some(date) = self.ranked_date {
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

    fn request(&self, job: impl FnOnce(&dyn crate::online::Backend) -> Reply + Send + 'static) {
        if let Some(online) = &self.online {
            online.request(job);
        }
    }

    fn begin_daily(&mut self) {
        if self.online.is_none() {
            return;
        }
        match self.login.clone() {
            // Already known this session: no need to ask again.
            Some(login) => self.start_ranked_run(&login),
            None => {
                self.screen = Screen::Connecting;
                self.request(|backend| Reply::WhoAmI(backend.whoami()));
            }
        }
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
        let date = (self.today)();
        self.board.loading = true;
        self.request(move |backend| Reply::Board(board, backend.board(board, date)));
    }

    fn send_submission(&mut self) {
        let Some((date, replay)) = self.pending_replay.clone() else {
            return;
        };
        self.submission = Submission::Sending;
        self.submit_attempts += 1;
        self.request(move |backend| Reply::Submitted(backend.submit(date, &replay)));
    }

    fn step_online(&mut self, dt: f32) {
        if self.submit_retry_in > 0.0 {
            self.submit_retry_in -= dt;
            if self.submit_retry_in <= 0.0 {
                self.send_submission();
            }
        }
        // Handling one reply can send the next request. Go round a few times
        // so a chain of quick answers is dealt with in one frame.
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
            Reply::WhoAmI(result) => {
                // The player may have backed out while it was in flight.
                if self.screen != Screen::Connecting {
                    return;
                }
                match result {
                    Ok(login) => {
                        self.login = Some(login.clone());
                        self.start_ranked_run(&login);
                    }
                    Err(error) => {
                        self.notice = Some(format!("{}. Play works offline.", sentence(&error)));
                        self.screen = Screen::Title;
                    }
                }
            }
            Reply::Submitted(result) => {
                if self.submission != Submission::Sending {
                    return;
                }
                match result {
                    Ok(receipt) => {
                        self.pending_replay = None;
                        self.submission = Submission::Accepted(receipt);
                        // The boards are about to change; fetch afresh next time.
                        self.board = BoardView::new();
                    }
                    Err(error)
                        if error.is_temporary() && self.submit_attempts < SUBMIT_ATTEMPTS =>
                    {
                        self.submit_retry_in = SUBMIT_RETRY_DELAY;
                    }
                    Err(error) => {
                        self.pending_replay = None;
                        self.submission = Submission::Failed(sentence(&error));
                    }
                }
            }
            Reply::Board(board, result) => {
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
    //! A stand-in for GitHub in tests. Like the real workflow, it scores a
    //! submitted run by replaying it with the board crate's checker.

    use std::sync::{Arc, Mutex};

    use typeslayer_board::{Submission, evaluate};
    use typeslayer_core::{Date, WordBank};

    use crate::online::{ApiError, Backend, Board, BoardFile, Receipt};

    pub const TODAY: Date = Date {
        year: 2026,
        month: 12,
        day: 1,
    };

    #[derive(Default)]
    pub struct State {
        /// Who `gh` says is signed in. `None`: nobody.
        pub login: Option<String>,
        pub gh_installed: bool,
        pub offline: bool,
        /// Fail this many submissions with a network error first.
        pub flaky_submits: u32,
        pub daily: BoardFile,
        pub all_time: BoardFile,
        /// What the checker made of each submission.
        pub verdicts: Vec<Result<u64, String>>,
        pub calls: Vec<String>,
    }

    #[derive(Clone)]
    pub struct FakeGitHub(pub Arc<Mutex<State>>);

    impl FakeGitHub {
        pub fn signed_in_as(login: &str) -> Self {
            Self(Arc::new(Mutex::new(State {
                login: Some(login.to_string()),
                gh_installed: true,
                ..State::default()
            })))
        }

        pub fn state(&self) -> std::sync::MutexGuard<'_, State> {
            self.0.lock().expect("fake GitHub state")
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

    impl Backend for FakeGitHub {
        fn whoami(&self) -> Result<String, ApiError> {
            let state = self.begin("whoami")?;
            if !state.gh_installed {
                return Err(ApiError::NoGh);
            }
            state.login.clone().ok_or(ApiError::NotSignedIn)
        }

        fn submit(&self, date: Date, replay: &str) -> Result<Receipt, ApiError> {
            let mut state = self.begin("submit")?;
            if state.flaky_submits > 0 {
                state.flaky_submits -= 1;
                return Err(ApiError::Offline("dropped".into()));
            }
            let login = state.login.clone().ok_or(ApiError::NotSignedIn)?;
            // What the workflow would do with the issue.
            let bank = WordBank::builtin().expect("built-in word list");
            let submission = Submission {
                date,
                replay: replay.to_string(),
            };
            let parsed = Submission::parse(&submission.body()).expect("the game's own format");
            match evaluate(&bank, &login, TODAY, &parsed) {
                Ok(entry) => {
                    state.verdicts.push(Ok(entry.score));
                    state.daily.offer(&entry);
                    state.all_time.offer(&entry);
                }
                Err(rejection) => state.verdicts.push(Err(rejection.to_string())),
            }
            let number = state.verdicts.len();
            Ok(Receipt {
                url: format!("https://github.com/octo-org/typeslayer/issues/{number}"),
            })
        }

        fn board(&self, board: Board, _: Date) -> Result<BoardFile, ApiError> {
            let state = self.begin(match board {
                Board::Daily => "board daily",
                Board::AllTime => "board alltime",
            })?;
            Ok(match board {
                Board::Daily => state.daily.clone(),
                Board::AllTime => state.all_time.clone(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::testing::{FakeGitHub, TODAY};
    use super::*;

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

    /// An app talking to a fake GitHub, with replies arriving at once.
    fn online_app(login: &str) -> (App, FakeGitHub) {
        let github = FakeGitHub::signed_in_as(login);
        let setup = OnlineSetup {
            online: Some(Online::inline(Arc::new(github.clone()))),
            ranked_bank: bank(),
            today: Box::new(|| TODAY),
        };
        (App::new(bank(), 7, ScoreStore::in_memory(), setup), github)
    }

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
        // Let any reply that key provoked be handled, as the next frame would.
        app.tick(0.001);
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
        let (a, _) = online_app("octocat");
        assert_eq!(
            a.menu(),
            [
                MenuItem::Play,
                MenuItem::Daily,
                MenuItem::Leaderboard,
                MenuItem::Quit
            ]
        );
        assert!(a.online_enabled());
        assert_eq!(a.login(), None, "nobody is asked who they are until needed");
    }

    #[test]
    fn a_daily_run_uses_the_players_own_seed_for_today() {
        let (mut a, github) = online_app("OctoCat");
        choose(&mut a, MenuItem::Daily);
        assert_eq!(a.screen(), Screen::Playing);
        assert_eq!(a.login(), Some("OctoCat"));
        assert_eq!(a.ranked_date(), Some(TODAY));
        assert_eq!(a.game().seed(), ranked_seed(TODAY, "octocat"));
        assert_eq!(github.state().calls, ["whoami"]);

        // Someone else gets a different run on the same day.
        let (mut b, _) = online_app("hubot");
        choose(&mut b, MenuItem::Daily);
        assert_ne!(b.game().seed(), a.game().seed());
    }

    #[test]
    fn a_daily_run_is_handed_in_and_holds_up_when_checked() {
        let (mut a, github) = online_app("octocat");
        choose(&mut a, MenuItem::Daily);
        play_a_short_run(&mut a);

        let Submission::Accepted(receipt) = a.submission().clone() else {
            panic!("not accepted: {:?}", a.submission());
        };
        assert!(receipt.url.ends_with("/issues/1"), "{}", receipt.url);
        // The checker replayed the run and arrived at the same score.
        let score = a.game().stats().score;
        assert!(score > 0);
        assert_eq!(github.state().verdicts, [Ok(score)]);
        assert_eq!(
            github
                .state()
                .daily
                .standing("octocat")
                .map(|(rank, e)| (rank, e.score)),
            Some((1, score))
        );
        // It also went into the local table.
        assert_eq!(a.last_rank(), Some(0));

        // Enter plays the daily run again without asking who we are again.
        press(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::Playing);
        assert_eq!(a.game().seed(), ranked_seed(TODAY, "octocat"));
        assert_eq!(a.submission(), &Submission::NotRanked);
        let whoamis = github
            .state()
            .calls
            .iter()
            .filter(|c| *c == "whoami")
            .count();
        assert_eq!(whoamis, 1);
    }

    #[test]
    fn a_local_run_is_never_submitted() {
        let (mut a, github) = online_app("octocat");
        choose(&mut a, MenuItem::Play);
        play_a_short_run(&mut a);
        assert_eq!(a.submission(), &Submission::NotRanked);
        assert_eq!(a.ranked_date(), None);
        assert!(github.state().calls.is_empty());
    }

    #[test]
    fn without_gh_or_a_sign_in_the_player_is_told_what_to_do() {
        let (mut a, github) = online_app("octocat");
        github.state().gh_installed = false;
        choose(&mut a, MenuItem::Daily);
        assert_eq!(a.screen(), Screen::Title);
        assert!(
            a.notice().is_some_and(|n| n.contains("cli.github.com")),
            "{:?}",
            a.notice()
        );

        github.state().gh_installed = true;
        github.state().login = None;
        choose(&mut a, MenuItem::Daily);
        assert_eq!(a.screen(), Screen::Title);
        assert!(
            a.notice().is_some_and(|n| n.contains("gh auth login")),
            "{:?}",
            a.notice()
        );

        // Local play still works and clears the notice.
        choose(&mut a, MenuItem::Play);
        assert_eq!(a.screen(), Screen::Playing);
        assert_eq!(a.notice(), None);
    }

    #[test]
    fn being_offline_falls_back_to_the_title_with_a_notice() {
        let (mut a, github) = online_app("octocat");
        github.state().offline = true;
        choose(&mut a, MenuItem::Daily);
        assert_eq!(a.screen(), Screen::Title);
        assert_eq!(
            a.notice(),
            Some("Could not reach GitHub. Play works offline.")
        );
    }

    #[test]
    fn a_dropped_submission_is_retried() {
        let (mut a, github) = online_app("octocat");
        choose(&mut a, MenuItem::Daily);
        github.state().flaky_submits = 2;
        for frame in 0..(30 * 20) {
            a.tick(1.0 / 30.0);
            if frame % 20 == 0 {
                kill_one(&mut a);
            }
        }
        run_until_over(&mut a);
        a.tick(0.001);
        assert_eq!(a.submission(), &Submission::Sending, "first try dropped");
        run(&mut a, SUBMIT_RETRY_DELAY * 2.0 + 1.0);
        assert!(matches!(a.submission(), Submission::Accepted(_)));
        let submits = github
            .state()
            .calls
            .iter()
            .filter(|c| *c == "submit")
            .count();
        assert_eq!(submits, 3);
    }

    #[test]
    fn a_submission_that_keeps_failing_gives_up_with_a_message() {
        let (mut a, github) = online_app("octocat");
        choose(&mut a, MenuItem::Daily);
        run(&mut a, 3.0);
        kill_one(&mut a);
        github.state().offline = true;
        run_until_over(&mut a);
        run(&mut a, SUBMIT_RETRY_DELAY * 4.0);
        assert_eq!(
            a.submission(),
            &Submission::Failed("Could not reach GitHub".to_string())
        );
        let submits = github
            .state()
            .calls
            .iter()
            .filter(|c| *c == "submit")
            .count();
        assert_eq!(submits, SUBMIT_ATTEMPTS as usize);
        // The run still counts locally.
        assert_eq!(a.scores().board().entries().len(), 1);
    }

    #[test]
    fn backing_out_while_connecting_ignores_the_late_answer() {
        let github = FakeGitHub::signed_in_as("octocat");
        // Not inline: the reply is only seen when polled.
        let setup = OnlineSetup {
            online: Some(Online::new(Arc::new(github))),
            ranked_bank: bank(),
            today: Box::new(|| TODAY),
        };
        let mut a = App::new(bank(), 7, ScoreStore::in_memory(), setup);
        a.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert_eq!(a.screen(), Screen::Connecting);
        a.on_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert_eq!(a.screen(), Screen::Title);
        std::thread::sleep(std::time::Duration::from_millis(100));
        run(&mut a, 0.5);
        assert_eq!(a.screen(), Screen::Title, "the late reply starts nothing");
        assert!(!a.should_quit());
    }

    #[test]
    fn the_leaderboard_shows_both_boards() {
        let (mut a, github) = online_app("octocat");
        choose(&mut a, MenuItem::Daily);
        play_a_short_run(&mut a);
        press(&mut a, KeyCode::Tab);

        choose(&mut a, MenuItem::Leaderboard);
        assert_eq!(a.screen(), Screen::Leaderboard);
        assert_eq!(a.board().board, Board::Daily);
        let Some(Ok(board)) = a.board().shown() else {
            panic!("no board: {:?}", a.board());
        };
        assert_eq!(board.entries.len(), 1);
        assert_eq!(board.standing("octocat").map(|(rank, _)| rank), Some(1));
        assert!(!a.board().loading);

        press(&mut a, KeyCode::Right);
        assert_eq!(a.board().board, Board::AllTime);
        assert!(matches!(a.board().shown(), Some(Ok(_))));
        // Going back does not fetch again; Enter does.
        let calls = github.state().calls.len();
        press(&mut a, KeyCode::Left);
        assert_eq!(github.state().calls.len(), calls);
        press(&mut a, KeyCode::Enter);
        assert_eq!(github.state().calls.len(), calls + 1);

        press(&mut a, KeyCode::Esc);
        assert_eq!(a.screen(), Screen::Title);
    }

    #[test]
    fn the_leaderboard_can_be_read_without_signing_in() {
        let (mut a, github) = online_app("octocat");
        github.state().login = None;
        github.state().gh_installed = false;
        choose(&mut a, MenuItem::Leaderboard);
        assert!(matches!(a.board().shown(), Some(Ok(_))));
        assert_eq!(github.state().calls, ["board daily"]);
    }

    #[test]
    fn the_leaderboard_reports_being_offline() {
        let (mut a, github) = online_app("octocat");
        github.state().offline = true;
        choose(&mut a, MenuItem::Leaderboard);
        assert_eq!(
            a.board().shown(),
            Some(&Err("Could not reach GitHub".to_string()))
        );
    }
}
