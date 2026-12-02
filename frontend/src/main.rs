//! The `typeslayer` binary: argument handling, terminal setup and teardown,
//! and the frame loop. All game logic is in `typeslayer-core`; all drawing is
//! in `frontend::ui`.

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use std::sync::Arc;

use frontend::app::{App, OnlineSetup};
use frontend::cli::{self, Command, PlayOptions, ScoresOption, SimOptions, USAGE};
use frontend::online::Online;
use frontend::online::github::GitHub;
use frontend::scores::{self, ScoreStore};
use frontend::{simulate, ui};
use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{self, Event};
use typeslayer_core::{Date, WordBank};

/// The repository that holds the leaderboard, as `owner/name`, compiled in
/// from `frontend/leaderboard-repo.txt`. Empty turns the leaderboard off.
const LEADERBOARD_REPO: &str = include_str!("../leaderboard-repo.txt");

/// Time between frames: 30 per second is plenty for a grid of characters.
const FRAME: Duration = Duration::from_millis(33);

fn main() -> ExitCode {
    let command = match cli::parse(std::env::args_os().skip(1)) {
        Ok(command) => command,
        Err(error) => {
            print_error(&format!("{error}\n\n{USAGE}"));
            return ExitCode::from(2);
        }
    };
    let result = match command {
        Command::Help => {
            print_out(USAGE);
            Ok(())
        }
        Command::Version => {
            print_out(concat!("typeslayer ", env!("CARGO_PKG_VERSION")));
            Ok(())
        }
        Command::Simulate(options) => run_simulation(&options),
        Command::Play(options) => play(&options),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            print_error(&message);
            ExitCode::FAILURE
        }
    }
}

fn play(options: &PlayOptions) -> Result<(), String> {
    let bank = load_bank(options.words.as_deref())?;
    let scores = match &options.scores {
        ScoresOption::Disabled => ScoreStore::in_memory(),
        ScoresOption::File(path) => ScoreStore::open(path.clone()),
        ScoresOption::Default => match scores::default_path(|name| std::env::var_os(name)) {
            Some(path) => ScoreStore::open(path),
            None => ScoreStore::in_memory(),
        },
    };
    let seed = options.seed.unwrap_or_else(seed_from_clock);
    let setup = online_setup(options)?;
    let mut app = App::new(bank, seed, scores, setup);

    // `try_init` also installs a panic hook that restores the terminal, so
    // even a bug cannot leave the shell in raw mode.
    let mut terminal =
        ratatui::try_init().map_err(|error| format!("could not set up the terminal: {error}"))?;
    let result = run(&mut terminal, &mut app);
    ratatui::restore();
    result.map_err(|error| format!("terminal error: {error}"))
}

/// Works out whether this launch has a leaderboard to talk to.
fn online_setup(options: &PlayOptions) -> Result<OnlineSetup, String> {
    // Daily runs always use the built-in words: the checker uses them too.
    let ranked_bank =
        WordBank::builtin().map_err(|error| format!("built-in word list: {error}"))?;
    if options.offline {
        return Ok(OnlineSetup::offline(ranked_bank));
    }
    // TYPESLAYER_LEADERBOARD overrides the repository named in the build,
    // which is how a fork points the game at its own board.
    let repo =
        std::env::var("TYPESLAYER_LEADERBOARD").unwrap_or_else(|_| LEADERBOARD_REPO.to_string());
    let Some(github) = GitHub::new(&repo) else {
        return Ok(OnlineSetup::offline(ranked_bank));
    };
    Ok(OnlineSetup {
        online: Some(Online::new(Arc::new(github))),
        ranked_bank,
        today: Box::new(today_utc),
    })
}

/// Today's date in UTC, from the system clock.
fn today_utc() -> Date {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    Date::from_days_since_epoch((seconds / 86_400) as i64)
}

fn run(terminal: &mut DefaultTerminal, app: &mut App) -> io::Result<()> {
    let mut last_tick = Instant::now();
    while !app.should_quit() {
        let size = terminal.size()?;
        app.set_viewport(size.width, size.height);
        terminal.draw(|frame| ui::draw(frame, app))?;

        // Handle every key that arrives before the next frame is due.
        let deadline = last_tick + FRAME;
        loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            if !event::poll(wait)? {
                break;
            }
            if let Event::Key(key) = event::read()? {
                app.on_key(key);
            }
            if app.should_quit() || Instant::now() >= deadline {
                break;
            }
        }

        let now = Instant::now();
        app.tick(now.duration_since(last_tick).as_secs_f32());
        last_tick = now;
    }
    Ok(())
}

fn run_simulation(options: &SimOptions) -> Result<(), String> {
    let bank = load_bank(options.words.as_deref())?;
    print_out(simulate::report(&bank, options).trim_end());
    Ok(())
}

/// The built-in words, or the override file if one was given. The file is
/// read here; parsing and validation happen in core.
fn load_bank(path: Option<&Path>) -> Result<WordBank, String> {
    match path {
        None => WordBank::builtin().map_err(|error| format!("built-in word list: {error}")),
        Some(path) => {
            let bytes = std::fs::read(path)
                .map_err(|error| format!("could not read {}: {error}", path.display()))?;
            let text = String::from_utf8(bytes)
                .map_err(|_| format!("{} is not UTF-8 text", path.display()))?;
            WordBank::parse(&text).map_err(|error| format!("{}: {error}", path.display()))
        }
    }
}

fn seed_from_clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        // Truncation is fine: only the fast-changing low bits matter.
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0)
}

/// `println!` panics if stdout is closed (`typeslayer --help | head -1`).
/// These do not.
fn print_out(text: &str) {
    let _ = writeln!(io::stdout(), "{text}");
}

fn print_error(text: &str) {
    let _ = writeln!(io::stderr(), "typeslayer: {text}");
}
