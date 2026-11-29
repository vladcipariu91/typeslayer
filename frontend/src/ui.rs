//! Drawing. Everything here is a pure function of [`App`]: it reads state and
//! writes cells, nothing else.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use typeslayer_core::{Enemy, EnemyKind};

use crate::app::{App, MenuItem, PlayersItem, Screen, Submission};
use crate::online::{Board, TopEntry};
use crate::scores::ScoreEntry;

/// Smallest terminal the game will draw in.
pub const MIN_WIDTH: u16 = 60;
pub const MIN_HEIGHT: u16 = 20;

/// Seconds-to-arrival below which an enemy is drawn as an emergency.
const DANGER_ETA: f32 = 2.5;
const HP_BAR_WIDTH: usize = 20;

const LOGO: [&str; 6] = [
    r" _____                      _                       ",
    r"|_   _|   _ _ __   ___  ___| | __ _ _   _  ___ _ __ ",
    r"  | || | | | '_ \ / _ \/ __| |/ _` | | | |/ _ \ '__|",
    r"  | || |_| | |_) |  __/\__ \ | (_| | |_| |  __/ |   ",
    r"  |_| \__, | .__/ \___||___/_|\__,_|\__, |\___|_|   ",
    r"      |___/|_|                      |___/           ",
];

/// Style of the letters already typed on a targeted enemy.
pub(crate) const TYPED: Style = Style::new()
    .fg(Color::Black)
    .bg(Color::Yellow)
    .add_modifier(Modifier::BOLD);
/// Style of the letters still to type on a targeted enemy.
pub(crate) const TARGET_REST: Style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);

const DIM: Style = Style::new().fg(Color::DarkGray);
const KEY: Style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);

/// Draws the whole screen.
pub fn draw(frame: &mut Frame, app: &App) {
    let area = frame.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        draw_too_small(frame, area);
        return;
    }
    match app.screen() {
        Screen::Title => draw_title(frame, area, app),
        Screen::Playing => draw_game(frame, area, app, false),
        Screen::Paused => {
            draw_game(frame, area, app, true);
            draw_pause(frame, area);
        }
        Screen::GameOver => draw_summary(frame, area, app),
        Screen::Connecting => draw_connecting(frame, area),
        Screen::NameEntry => draw_name_entry(frame, area, app),
        Screen::Recover => draw_recover(frame, area, app),
        Screen::ShowCode => draw_show_code(frame, area, app),
        Screen::Players => draw_players(frame, area, app),
        Screen::Leaderboard => draw_leaderboard(frame, area, app),
    }
}

fn draw_too_small(frame: &mut Frame, area: Rect) {
    let text = vec![
        Line::from("Terminal too small"),
        Line::from(format!(
            "need {MIN_WIDTH}x{MIN_HEIGHT}, have {}x{}",
            area.width, area.height
        )),
        Line::from("The game is paused."),
    ];
    frame.render_widget(Paragraph::new(text).centered(), area);
}

// ----- title ----------------------------------------------------------------

fn draw_title(frame: &mut Frame, area: Rect, app: &App) {
    let menu = app.menu();
    // Lines the page cannot do without: logo, a gap, the menu, a gap, keys.
    let essential = LOGO.len() + 1 + menu.len() + 2;
    let mut spare = usize::from(area.height.saturating_sub(2)).saturating_sub(essential);

    let mut lines: Vec<Line> = LOGO
        .iter()
        .map(|row| Line::styled(*row, Style::new().fg(Color::LightRed)))
        .collect();
    lines.push(Line::default());

    // Everything below is fitted in only as far as the terminal is tall.
    if spare >= 3 {
        lines.push(Line::from(
            "Words march on you. Type them before they arrive.",
        ));
        lines.push(Line::styled(
            "No rounds, no finish line: it gets harder until you fall.",
            DIM,
        ));
        lines.push(Line::default());
        spare -= 3;
    }
    if let Some(notice) = app.notice()
        && spare >= 2
    {
        lines.push(Line::styled(
            notice.to_string(),
            Style::new().fg(Color::Red),
        ));
        lines.push(Line::default());
        spare -= 2;
    }
    let entries = app.scores().board().entries();
    if spare >= 3 {
        if entries.is_empty() {
            lines.push(Line::styled("No high scores yet.", DIM));
        } else {
            lines.push(Line::styled(
                "HIGH SCORES",
                Style::new().add_modifier(Modifier::BOLD),
            ));
            for (rank, entry) in entries.iter().take(spare - 2).enumerate() {
                lines.push(score_line(rank, entry, false));
            }
        }
        lines.push(Line::default());
    }

    for (index, item) in menu.iter().enumerate() {
        let label = match item {
            MenuItem::Play => "Play".to_string(),
            MenuItem::Daily => "Daily run (ranked)".to_string(),
            MenuItem::Leaderboard => "Leaderboard".to_string(),
            MenuItem::Player => match app.profiles().current() {
                Some(profile) => format!("Player: {}", profile.name),
                None => "Player: choose a name".to_string(),
            },
            MenuItem::Quit => "Quit".to_string(),
        };
        lines.push(menu_line(&label, index == app.menu_index()));
    }
    lines.push(Line::default());
    lines.push(keys_line(&[
        ("Up/Down", "move"),
        ("Enter", "select"),
        ("Esc", "quit"),
    ]));

    draw_centered_page(frame, area, lines, Color::DarkGray);
}

/// One row of a menu. The selected row is marked without relying on colour.
fn menu_line(label: &str, selected: bool) -> Line<'static> {
    if selected {
        Line::styled(format!("> {label} <"), KEY)
    } else {
        Line::from(format!("  {label}  "))
    }
}

fn score_line(rank: usize, entry: &ScoreEntry, highlight: bool) -> Line<'static> {
    let text = format!(
        "{:>2}. {:>9}   level {:>2}   {:>5}   {:>3} wpm   {:>3}%",
        rank + 1,
        group_digits(entry.score),
        entry.level,
        clock(entry.seconds),
        entry.wpm,
        entry.accuracy,
    );
    let style = if highlight {
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::new()
    };
    Line::styled(text, style)
}

fn keys_line(keys: &[(&'static str, &'static str)]) -> Line<'static> {
    let mut spans = Vec::new();
    for (index, (key, action)) in keys.iter().enumerate() {
        if index > 0 {
            spans.push(Span::raw("    "));
        }
        spans.push(Span::styled(*key, KEY));
        spans.push(Span::raw(" "));
        spans.push(Span::raw(*action));
    }
    Line::from(spans)
}

/// Draws lines centred both ways inside a bordered page.
fn draw_centered_page(frame: &mut Frame, area: Rect, lines: Vec<Line>, border: Color) {
    let block = Block::bordered().border_style(Style::new().fg(border));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let height = u16::try_from(lines.len())
        .unwrap_or(u16::MAX)
        .min(inner.height);
    let top = inner.y + (inner.height - height) / 2;
    let body = Rect::new(inner.x, top, inner.width, height);
    frame.render_widget(Paragraph::new(lines).centered(), body);
}

// ----- end of run -------------------------------------------------------------

fn draw_summary(frame: &mut Frame, area: Rect, app: &App) {
    let game = app.game();
    let stats = game.stats();
    let (headline, colour) = ("Y O U   W E R E   O V E R R U N", Color::Red);
    let rows = [
        ("Score", group_digits(stats.score)),
        ("Level", game.level().to_string()),
        ("Time", clock(stats.elapsed.max(0.0) as u32)),
        ("Kills", stats.kills.to_string()),
        ("Bosses", stats.bosses_killed.to_string()),
        ("Best combo", stats.max_combo.to_string()),
        ("Speed", format!("{:.0} WPM", stats.wpm())),
        ("Accuracy", format!("{:.0}%", stats.accuracy() * 100.0)),
        ("Seed", game.seed().to_string()),
    ];

    let mut lines = vec![
        Line::styled(
            headline,
            Style::new().fg(colour).add_modifier(Modifier::BOLD),
        ),
        Line::default(),
    ];
    for (label, value) in rows {
        lines.push(Line::from(vec![
            Span::styled(format!("{label:<12}"), DIM),
            Span::styled(
                format!("{value:>14}"),
                Style::new().add_modifier(Modifier::BOLD),
            ),
        ]));
    }
    lines.push(Line::default());
    match app.last_rank() {
        Some(rank) => lines.push(Line::styled(
            format!("New high score: #{}", rank + 1),
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
        )),
        None => lines.push(Line::styled("Not a high score this time.", DIM)),
    }
    if let Some(date) = app.ranked_date() {
        lines.push(submission_line(date, app.submission()));
    }
    if let Some(notice) = app.notice() {
        lines.push(Line::styled(
            notice.to_string(),
            Style::new().fg(Color::Red),
        ));
    }
    lines.push(Line::default());
    lines.push(keys_line(&[
        ("Enter", "play again"),
        ("Tab", "title"),
        ("Esc", "quit"),
    ]));

    draw_centered_page(frame, area, lines, colour);
}

/// What the leaderboard made of a daily run.
fn submission_line(date: &str, submission: &Submission) -> Line<'static> {
    match submission {
        Submission::NotRanked => Line::default(),
        Submission::Sending => Line::styled(
            format!("Daily run {date}: submitting to the leaderboard..."),
            DIM,
        ),
        Submission::Accepted(result) if result.improved => Line::styled(
            format!("Daily run {date}: #{} on the leaderboard", result.rank),
            Style::new().fg(Color::Green).add_modifier(Modifier::BOLD),
        ),
        Submission::Accepted(result) => Line::from(format!(
            "Daily run {date}: your best stays {} (#{})",
            group_digits(result.best),
            result.rank
        )),
        Submission::Failed(reason) => Line::styled(
            format!("Not submitted: {reason}"),
            Style::new().fg(Color::Red),
        ),
    }
}

// ----- online screens -------------------------------------------------------

fn heading(text: &'static str) -> Line<'static> {
    Line::styled(text, Style::new().add_modifier(Modifier::BOLD))
}

/// A labelled text field. The active one gets a marker and a cursor.
fn field_line(label: &str, value: &str, active: bool) -> Line<'static> {
    let marker = if active { "> " } else { "  " };
    let cursor = if active { "_" } else { " " };
    Line::from(vec![
        Span::styled(format!("{marker}{label:<6}"), DIM),
        Span::styled(format!("{value}{cursor}"), KEY),
    ])
}

/// The line under a form: an error, a progress note, or nothing.
fn form_status(app: &App, working: &'static str) -> Line<'static> {
    if app.busy() {
        Line::styled(working, DIM)
    } else if let Some(error) = app.form_error() {
        Line::styled(error.to_string(), Style::new().fg(Color::Red))
    } else {
        Line::default()
    }
}

fn draw_connecting(frame: &mut Frame, area: Rect) {
    let lines = vec![
        Line::from("Asking the leaderboard for today's run..."),
        Line::default(),
        keys_line(&[("Esc", "cancel")]),
    ];
    draw_centered_page(frame, area, lines, Color::DarkGray);
}

fn draw_name_entry(frame: &mut Frame, area: Rect, app: &App) {
    let lines = vec![
        heading("CHOOSE A NAME"),
        Line::default(),
        Line::from("This is how you appear on the leaderboard."),
        Line::styled("3 to 16 letters, digits or underscores.", DIM),
        Line::default(),
        field_line("Name", app.name_input(), true),
        Line::default(),
        form_status(app, "Checking that the name is free..."),
        Line::default(),
        keys_line(&[
            ("Enter", "confirm"),
            ("Tab", "I have a name"),
            ("Esc", "back"),
        ]),
    ];
    draw_centered_page(frame, area, lines, Color::DarkGray);
}

fn draw_recover(frame: &mut Frame, area: Rect, app: &App) {
    let lines = vec![
        heading("SIGN IN TO YOUR NAME"),
        Line::default(),
        Line::from("Enter the name and its recovery code."),
        Line::styled("The code was shown when the name was created.", DIM),
        Line::default(),
        field_line("Name", app.name_input(), app.recover_field() == 0),
        field_line("Code", app.code_input(), app.recover_field() == 1),
        Line::default(),
        form_status(app, "Checking..."),
        Line::default(),
        keys_line(&[("Enter", "next"), ("Tab", "other field"), ("Esc", "back")]),
    ];
    draw_centered_page(frame, area, lines, Color::DarkGray);
}

fn draw_show_code(frame: &mut Frame, area: Rect, app: &App) {
    let (name, code) = app.shown_code().unwrap_or(("", ""));
    let lines = vec![
        heading("WRITE THIS DOWN"),
        Line::default(),
        Line::from(format!("Recovery code for {name}:")),
        Line::default(),
        Line::styled(
            code.to_string(),
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
        ),
        Line::default(),
        Line::from("You need it to use this name on another computer."),
        Line::styled(
            "It is not shown again, but Player can issue a new one.",
            DIM,
        ),
        Line::default(),
        keys_line(&[("Enter", "continue")]),
    ];
    draw_centered_page(frame, area, lines, Color::Yellow);
}

fn draw_players(frame: &mut Frame, area: Rect, app: &App) {
    let current = app.profiles().current().map(|p| p.name.clone());
    let mut lines = vec![heading("PLAYERS ON THIS COMPUTER"), Line::default()];
    for (index, item) in app.players_items().iter().enumerate() {
        let label = match item {
            PlayersItem::Select(position) => match app.profiles().players().get(*position) {
                Some(profile) if Some(&profile.name) == current.as_ref() => {
                    format!("{} (playing)", profile.name)
                }
                Some(profile) => profile.name.clone(),
                None => String::new(),
            },
            PlayersItem::Add => "Add a new name".to_string(),
            PlayersItem::Recover => "I already have a name".to_string(),
            PlayersItem::NewCode => format!(
                "New recovery code for {}",
                current.as_deref().unwrap_or("this player")
            ),
            PlayersItem::Back => "Back".to_string(),
        };
        lines.push(menu_line(&label, index == app.players_index()));
    }
    lines.push(Line::default());
    lines.push(form_status(app, "Asking for a new code..."));
    lines.push(keys_line(&[
        ("Up/Down", "move"),
        ("Enter", "select"),
        ("Esc", "back"),
    ]));
    draw_centered_page(frame, area, lines, Color::DarkGray);
}

fn top_line(entry: &TopEntry, mine: bool) -> Line<'static> {
    let text = format!(
        "{:>4}  {:<16} {:>10}   lvl {:>2}  {:>5}  {:>3} wpm  {:>3}%",
        format!("#{}", entry.rank),
        entry.name,
        group_digits(entry.score),
        entry.level,
        clock(entry.seconds),
        entry.wpm,
        entry.accuracy,
    );
    if mine {
        Line::styled(text, KEY)
    } else {
        Line::from(text)
    }
}

fn draw_leaderboard(frame: &mut Frame, area: Rect, app: &App) {
    let view = app.board();
    let tab = |label: &'static str, board: Board| {
        if view.board == board {
            Span::styled(format!("[ {label} ]"), KEY)
        } else {
            Span::styled(format!("  {label}  "), DIM)
        }
    };
    let mut lines = vec![
        Line::from(vec![
            Span::styled("LEADERBOARD   ", Style::new().add_modifier(Modifier::BOLD)),
            tab("Today", Board::Daily),
            tab("All time", Board::AllTime),
        ]),
        Line::default(),
    ];

    let me = app.profiles().current().map(|p| p.name.as_str());
    // Header, gap, the "you" line, a gap and the keys all need room too.
    let room = usize::from(area.height.saturating_sub(2))
        .saturating_sub(7)
        .max(1);
    match view.shown() {
        None => lines.push(Line::styled("Loading...", DIM)),
        Some(Err(reason)) => lines.push(Line::styled(reason.clone(), Style::new().fg(Color::Red))),
        Some(Ok(top)) if top.entries.is_empty() => {
            lines.push(Line::styled(
                "Nobody has posted a run yet. Be the first.",
                DIM,
            ));
        }
        Some(Ok(top)) => {
            for entry in top.entries.iter().take(room) {
                let mine = me.is_some_and(|name| name.eq_ignore_ascii_case(&entry.name));
                lines.push(top_line(entry, mine));
            }
            lines.push(Line::default());
            match &top.me {
                Some(mine) => lines.push(Line::styled(
                    format!("You are #{} with {}", mine.rank, group_digits(mine.score)),
                    KEY,
                )),
                None if me.is_some() => {
                    lines.push(Line::styled("You are not on this board yet.", DIM));
                }
                None => lines.push(Line::styled("Play the daily run to get on the board.", DIM)),
            }
        }
    }
    if view.loading && view.shown().is_some() {
        lines.push(Line::styled("Refreshing...", DIM));
    }
    lines.push(Line::default());
    lines.push(keys_line(&[
        ("Left/Right", "switch board"),
        ("Enter", "refresh"),
        ("Esc", "back"),
    ]));
    draw_centered_page(frame, area, lines, Color::DarkGray);
}

// ----- pause ----------------------------------------------------------------

fn draw_pause(frame: &mut Frame, area: Rect) {
    let popup = centered_rect(area, 40, 7);
    frame.render_widget(Clear, popup);
    let block = Block::bordered()
        .title(" PAUSED ")
        .border_style(Style::new().fg(Color::Yellow));
    let lines = vec![
        Line::default(),
        Line::from("Words are hidden while paused."),
        Line::default(),
        keys_line(&[("Enter", "resume"), ("Esc", "quit")]),
    ];
    frame.render_widget(Paragraph::new(lines).centered().block(block), popup);
}

fn centered_rect(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

// ----- the game ---------------------------------------------------------------

fn draw_game(frame: &mut Frame, area: Rect, app: &App, paused: bool) {
    let [header, field, input] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(8),
        Constraint::Length(3),
    ])
    .areas(area);
    draw_header(frame, header, app);
    draw_field(frame, field, app, paused);
    draw_input(frame, input, app, paused);
}

fn draw_header(frame: &mut Frame, area: Rect, app: &App) {
    let game = app.game();
    let player = game.player();
    let stats = game.stats();
    let progress = game.progress();

    let block = Block::bordered()
        .title(" TYPESLAYER ")
        .border_style(Style::new().fg(Color::DarkGray));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let ratio = if player.max_hp > 0 {
        (player.hp.max(0) as f32 / player.max_hp as f32).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let filled = ((ratio * HP_BAR_WIDTH as f32).ceil() as usize).min(HP_BAR_WIDTH);
    let hp_colour = if ratio > 0.5 {
        Color::Green
    } else if ratio > 0.25 {
        Color::Yellow
    } else {
        Color::Red
    };
    let boss_tag = if progress.boss_active {
        Span::styled(
            "    BOSS",
            Style::new()
                .fg(Color::LightRed)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::raw("")
    };
    let top = Line::from(vec![
        Span::raw(" HP "),
        Span::styled("█".repeat(filled), Style::new().fg(hp_colour)),
        Span::styled("░".repeat(HP_BAR_WIDTH - filled), DIM),
        Span::raw(format!(" {:>3}/{}", player.hp.max(0), player.max_hp)),
        Span::raw(format!(
            "    Level {}    {}",
            progress.level,
            clock(stats.elapsed.max(0.0) as u32)
        )),
        boss_tag,
        if app.ranked_date().is_some() {
            Span::styled("    DAILY", Style::new().fg(Color::Cyan))
        } else {
            Span::raw("")
        },
    ]);

    let combo_style = if stats.combo >= 10 {
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else {
        Style::new()
    };
    let bottom = Line::from(vec![
        Span::raw(format!(" Score {}", group_digits(stats.score))),
        Span::raw("    "),
        Span::styled(
            format!("Combo {} (x{:.2})", stats.combo, stats.combo_multiplier()),
            combo_style,
        ),
        Span::raw(format!(
            "    {:.0} WPM    {:.0}% acc",
            stats.wpm(),
            stats.accuracy() * 100.0
        )),
    ]);
    frame.render_widget(Paragraph::new(vec![top, bottom]), inner);
}

fn draw_input(frame: &mut Frame, area: Rect, app: &App, paused: bool) {
    let border = if app.mistake_flash() {
        Color::Red
    } else {
        Color::DarkGray
    };
    let block = Block::bordered().border_style(Style::new().fg(border));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let typed = if paused { "" } else { app.game().typed() };
    let left = Line::from(vec![
        Span::styled(" > ", DIM),
        Span::styled(
            typed.to_string(),
            Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD),
        ),
        Span::styled("_", DIM),
    ]);
    frame.render_widget(Paragraph::new(left), inner);
    let hint = Line::from(vec![Span::styled("Tab", KEY), Span::styled(" pause ", DIM)]);
    frame.render_widget(Paragraph::new(hint).right_aligned(), inner);
}

fn draw_field(frame: &mut Frame, area: Rect, app: &App, paused: bool) {
    let border = if app.hit_flash() {
        Color::Red
    } else {
        Color::DarkGray
    };
    let block = Block::bordered().border_style(Style::new().fg(border));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    if inner.width < 4 || inner.height < 3 {
        return;
    }

    // The bottom row is the line the player defends; enemies use the rest.
    let lanes = Rect::new(inner.x, inner.y, inner.width, inner.height - 1);
    let wall_y = inner.bottom() - 1;
    let buf = frame.buffer_mut();
    draw_wall(buf, inner, wall_y, app.hit_flash());
    if paused {
        return;
    }

    let game = app.game();
    // Farthest first, so the most urgent word is never covered.
    let mut enemies: Vec<&Enemy> = game.enemies().iter().collect();
    enemies.sort_by(|a, b| b.distance.total_cmp(&a.distance));
    for enemy in enemies {
        if enemy.kind == EnemyKind::Boss {
            draw_boss(buf, lanes, enemy, game.typed());
        } else {
            draw_enemy(buf, lanes, enemy, game.typed());
        }
    }

    for floater in app.floaters() {
        let colour = if floater.good {
            Color::Green
        } else {
            Color::Red
        };
        let mut style = Style::new().fg(colour).add_modifier(Modifier::BOLD);
        if floater.ttl < 0.25 {
            style = style.add_modifier(Modifier::DIM);
        }
        // Drift upwards as it ages.
        let rise = if floater.ttl < 0.4 { 1 } else { 0 };
        let width = text_width(&floater.text);
        let x = lanes.x + column_for(floater.lane, lanes.width, width);
        let y = lanes.y + row_for(floater.distance, lanes.height).saturating_sub(rise);
        put(buf, lanes, x, y, &Line::styled(floater.text.clone(), style));
    }

    let opening = game.enemies().is_empty() && game.stats().kills == 0;
    let message = match app.banner() {
        Some(banner) => Some(banner.text.clone()),
        None if opening => Some("Get ready".to_string()),
        None => None,
    };
    if let Some(text) = message {
        let width = text_width(&text).saturating_add(2);
        let x = lanes.x + lanes.width.saturating_sub(width) / 2;
        let y = lanes.y + lanes.height / 3;
        let style = Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD);
        put(buf, lanes, x, y, &Line::styled(format!(" {text} "), style));
    }
}

fn draw_wall(buf: &mut Buffer, inner: Rect, y: u16, hit: bool) {
    let style = if hit {
        Style::new().fg(Color::Red).add_modifier(Modifier::BOLD)
    } else {
        DIM
    };
    let wall = "═".repeat(usize::from(inner.width));
    put(buf, inner, inner.x, y, &Line::styled(wall, style));
    let you = " /^\\ ";
    let x = inner.x + inner.width.saturating_sub(text_width(you)) / 2;
    put(
        buf,
        inner,
        x,
        y,
        &Line::styled(you, Style::new().fg(Color::White)),
    );
}

/// A one-character badge so kinds can be told apart without colour.
fn marker(kind: EnemyKind) -> &'static str {
    match kind {
        EnemyKind::Grunt | EnemyKind::Boss => "",
        EnemyKind::Runner => "> ",
        EnemyKind::Brute => "# ",
        EnemyKind::Lurker => "~ ",
        EnemyKind::Splitter => "% ",
        EnemyKind::Shard => ". ",
        EnemyKind::Medic => "+ ",
    }
}

fn kind_colour(kind: EnemyKind) -> Color {
    match kind {
        EnemyKind::Grunt => Color::White,
        EnemyKind::Runner => Color::Cyan,
        EnemyKind::Brute => Color::Magenta,
        EnemyKind::Lurker => Color::Green,
        EnemyKind::Splitter => Color::LightBlue,
        EnemyKind::Shard => Color::LightCyan,
        EnemyKind::Boss => Color::LightRed,
        EnemyKind::Medic => Color::LightGreen,
    }
}

/// The word split into typed and untyped parts, styled accordingly.
fn word_spans(enemy: &Enemy, typed: &str) -> Vec<Span<'static>> {
    let word = enemy.word.as_str();
    if !typed.is_empty()
        && let Some(rest) = word.strip_prefix(typed)
    {
        return vec![
            Span::styled(typed.to_string(), TYPED),
            Span::styled(rest.to_string(), TARGET_REST),
        ];
    }
    let mut style = Style::new().fg(kind_colour(enemy.kind));
    if enemy.kind == EnemyKind::Medic {
        // A pickup, not a threat: always green, and bold so it stands out.
        style = style.add_modifier(Modifier::BOLD);
    } else if enemy.eta() < DANGER_ETA {
        style = Style::new()
            .fg(Color::LightRed)
            .add_modifier(Modifier::BOLD);
    }
    if !typed.is_empty() {
        // The player is busy with another word: fade the rest back.
        style = style.add_modifier(Modifier::DIM);
    }
    vec![Span::styled(word.to_string(), style)]
}

fn draw_enemy(buf: &mut Buffer, lanes: Rect, enemy: &Enemy, typed: &str) {
    let mut spans = vec![Span::styled(
        marker(enemy.kind),
        Style::new().fg(kind_colour(enemy.kind)),
    )];
    spans.extend(word_spans(enemy, typed));
    let line = Line::from(spans);
    let width = u16::try_from(line.width()).unwrap_or(u16::MAX);
    let x = lanes.x + column_for(enemy.lane, lanes.width, width);
    let y = lanes.y + row_for(enemy.distance, lanes.height);
    put(buf, lanes, x, y, &line);
}

fn draw_boss(buf: &mut Buffer, lanes: Rect, boss: &Enemy, typed: &str) {
    let frame_style = Style::new()
        .fg(kind_colour(EnemyKind::Boss))
        .add_modifier(Modifier::BOLD);
    let title = format!(" BOSS x{} ", boss.words_left);
    let word_width = text_width(&boss.word);
    let inner_width = (word_width + 2).max(text_width(&title) + 2);
    let width = inner_width + 2;
    let pad = usize::from(inner_width - word_width);
    let fill = usize::from(inner_width) - title.chars().count();

    let top = format!(
        "╔{}{}{}╗",
        "═".repeat(fill / 2),
        title,
        "═".repeat(fill - fill / 2)
    );
    let bottom = format!("╚{}╝", "═".repeat(usize::from(inner_width)));
    let mut middle = vec![Span::styled(
        format!("║{}", " ".repeat(pad / 2)),
        frame_style,
    )];
    middle.extend(word_spans(boss, typed));
    middle.push(Span::styled(
        format!("{}║", " ".repeat(pad - pad / 2)),
        frame_style,
    ));

    let x = lanes.x + column_for(boss.lane, lanes.width, width);
    // The box hangs above the boss's position; keep it on the field.
    let bottom_y = (lanes.y + row_for(boss.distance, lanes.height)).max(lanes.y + 2);
    put(buf, lanes, x, bottom_y - 2, &Line::styled(top, frame_style));
    put(buf, lanes, x, bottom_y - 1, &Line::from(middle));
    put(buf, lanes, x, bottom_y, &Line::styled(bottom, frame_style));
}

/// Writes a line at an absolute position, clipped to `bounds`.
fn put(buf: &mut Buffer, bounds: Rect, x: u16, y: u16, line: &Line) {
    let bounds = bounds.intersection(*buf.area());
    if x < bounds.x || x >= bounds.right() || y < bounds.y || y >= bounds.bottom() {
        return;
    }
    buf.set_line(x, y, line, bounds.right() - x);
}

/// Row within a field `rows` tall for a distance: 1.0 is the top row, 0.0 the
/// bottom one.
pub(crate) fn row_for(distance: f32, rows: u16) -> u16 {
    if rows == 0 {
        return 0;
    }
    let progress = if distance.is_finite() {
        (1.0 - distance).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (progress * f32::from(rows - 1)).round() as u16
}

/// Left column for something `width` cells wide in a field `total` cells
/// wide, so that it always fits when it can.
pub(crate) fn column_for(lane: f32, total: u16, width: u16) -> u16 {
    let free = total.saturating_sub(width);
    let lane = if lane.is_finite() {
        lane.clamp(0.0, 1.0)
    } else {
        0.5
    };
    (lane * f32::from(free)).round() as u16
}

fn text_width(text: &str) -> u16 {
    u16::try_from(Line::raw(text).width()).unwrap_or(u16::MAX)
}

/// Seconds as `m:ss`.
pub(crate) fn clock(seconds: u32) -> String {
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

/// `1234567` becomes `1,234,567`.
pub(crate) fn group_digits(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    use typeslayer_core::WordBank;

    use super::*;
    use crate::scores::ScoreStore;

    fn app() -> App {
        let bank = WordBank::builtin().expect("built-in word list");
        App::new(
            bank.clone(),
            7,
            ScoreStore::in_memory(),
            crate::app::OnlineSetup::offline(bank),
        )
    }

    fn press(app: &mut App, code: KeyCode) {
        app.on_key(KeyEvent::new(code, KeyModifiers::NONE));
    }

    fn run(app: &mut App, seconds: f32) {
        for _ in 0..(seconds * 30.0) as u32 {
            app.tick(1.0 / 30.0);
        }
    }

    fn type_word(app: &mut App, word: &str) {
        for c in word.chars() {
            press(app, KeyCode::Char(c));
        }
    }

    fn render(app: &App, width: u16, height: u16) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).expect("test terminal");
        terminal.draw(|frame| draw(frame, app)).expect("draw");
        terminal.backend().buffer().clone()
    }

    fn rows(buf: &Buffer) -> Vec<String> {
        let area = *buf.area();
        (area.y..area.bottom())
            .map(|y| {
                (area.x..area.right())
                    .map(|x| buf.cell((x, y)).map_or(" ", |cell| cell.symbol()))
                    .collect()
            })
            .collect()
    }

    fn text(buf: &Buffer) -> String {
        rows(buf).join("\n")
    }

    /// Position of the first occurrence of `needle`, as (column, row).
    fn find(buf: &Buffer, needle: &str) -> Option<(u16, u16)> {
        rows(buf).iter().enumerate().find_map(|(y, row)| {
            row.find(needle).map(|byte| {
                let column = row[..byte].chars().count();
                (column as u16, y as u16)
            })
        })
    }

    #[test]
    fn title_screen_shows_logo_and_keys() {
        let screen = text(&render(&app(), 80, 24));
        assert!(screen.contains(LOGO[2]), "{screen}");
        assert!(screen.contains("No high scores yet."));
        assert!(screen.contains("> Play <"), "{screen}");
        assert!(screen.contains("  Quit  "));
        assert!(screen.contains("Enter select"));
        assert!(screen.contains("Esc quit"));
        // No leaderboard in this build, so no leaderboard entries.
        assert!(!screen.contains("Daily run"));
    }

    #[test]
    fn logo_rows_line_up() {
        assert!(LOGO.iter().all(|row| row.len() == LOGO[0].len()));
        assert!(LOGO[0].len() <= usize::from(MIN_WIDTH) - 2);
    }

    #[test]
    fn title_screen_lists_high_scores() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        let word = a.game().enemies()[0].word.clone();
        type_word(&mut a, &word);
        run(&mut a, 240.0);
        assert_eq!(a.screen(), Screen::GameOver);
        press(&mut a, KeyCode::Tab);
        let screen = text(&render(&a, 80, 24));
        assert!(screen.contains("HIGH SCORES"), "{screen}");
        assert!(screen.contains(" 1. "), "{screen}");
        assert!(screen.contains("   level "), "{screen}");
        assert!(screen.contains(" wpm "), "{screen}");
    }

    #[test]
    fn playing_screen_shows_hud_enemy_and_input() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        let word = a.game().enemies()[0].word.clone();
        let buf = render(&a, 80, 24);
        let screen = text(&buf);
        assert!(screen.contains("TYPESLAYER"));
        assert!(screen.contains("HP "));
        assert!(screen.contains("100/100"));
        assert!(screen.contains("Level 1"));
        assert!(
            screen.contains("    0:0"),
            "elapsed time in the header:\n{screen}"
        );
        assert!(screen.contains("Score 0"));
        assert!(screen.contains("Combo 0 (x1.00)"));
        assert!(screen.contains("100% acc"));
        assert!(screen.contains("/^\\"));
        assert!(screen.contains("Tab pause"));
        assert!(
            screen.contains(&word),
            "enemy word {word} missing:\n{screen}"
        );
    }

    #[test]
    fn typed_prefix_is_highlighted_on_the_matching_enemy() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        // Let a second enemy arrive so there is a non-matching one too.
        run(&mut a, 7.0);
        assert!(a.game().enemies().len() >= 2);
        let target = a.game().enemies()[0].word.clone();
        let other = a.game().enemies()[1].word.clone();
        let prefix: String = target.chars().take(2).collect();
        type_word(&mut a, &prefix);
        assert_eq!(a.game().typed(), prefix);

        let buf = render(&a, 80, 24);
        let (x, y) = find(&buf, &target).expect("target word on screen");
        for offset in 0..target.len() as u16 {
            let cell = buf.cell((x + offset, y)).expect("cell");
            if offset < 2 {
                assert_eq!(cell.style().bg, TYPED.bg, "typed letter {offset}");
                assert_eq!(cell.style().fg, TYPED.fg);
            } else {
                assert_eq!(cell.style().fg, TARGET_REST.fg, "untyped letter {offset}");
                assert_ne!(cell.style().bg, TYPED.bg);
            }
        }

        let (ox, oy) = find(&buf, &other).expect("other word on screen");
        let cell = buf.cell((ox, oy)).expect("cell");
        assert_ne!(cell.style().bg, TYPED.bg);
        assert!(cell.modifier.contains(Modifier::DIM), "others fade back");

        // The input box echoes what was typed.
        assert!(text(&buf).contains(&format!(" > {prefix}_")));

        // Backspace removes the highlight again.
        press(&mut a, KeyCode::Backspace);
        press(&mut a, KeyCode::Backspace);
        let buf = render(&a, 80, 24);
        let (x, y) = find(&buf, &target).expect("target word on screen");
        assert_ne!(buf.cell((x, y)).expect("cell").style().bg, TYPED.bg);
    }

    #[test]
    fn enemies_move_down_the_screen() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 2.5);
        let word = a.game().enemies()[0].word.clone();
        let (_, before) = find(&render(&a, 80, 24), &word).expect("word");
        run(&mut a, 6.0);
        let (_, after) = find(&render(&a, 80, 24), &word).expect("word");
        assert!(after > before, "row {before} -> {after}");
    }

    #[test]
    fn pause_screen_hides_words() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        let word = a.game().enemies()[0].word.clone();
        press(&mut a, KeyCode::Tab);
        let screen = text(&render(&a, 80, 24));
        assert!(screen.contains("PAUSED"));
        assert!(screen.contains("Enter resume"));
        assert!(screen.contains("Esc quit"));
        assert!(!screen.contains(&format!(" {word} ")), "{screen}");
        assert_eq!(find(&render(&a, 80, 24), &word), None);
    }

    #[test]
    fn game_over_screen_shows_the_run() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        let word = a.game().enemies()[0].word.clone();
        type_word(&mut a, &word);
        run(&mut a, 240.0);
        assert_eq!(a.screen(), Screen::GameOver);
        let screen = text(&render(&a, 80, 24));
        assert!(screen.contains("O V E R R U N"), "{screen}");
        for label in [
            "Score",
            "Level",
            "Time",
            "Kills",
            "Bosses",
            "Best combo",
            "Speed",
            "Accuracy",
            "Seed",
        ] {
            assert!(screen.contains(label), "{label} missing");
        }
        assert!(screen.contains("New high score: #1"));
        assert!(screen.contains("Enter play again"));
        assert!(screen.contains("100%"));
    }

    #[test]
    fn boss_medic_and_level_show_on_screen() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        let (mut saw_boss, mut saw_medic) = (false, false);
        let mut frames = 0u32;
        // Play well (one word every 0.2 s) until the first boss is out.
        while a.screen() == Screen::Playing && frames < 30 * 400 && !saw_boss {
            a.tick(1.0 / 30.0);
            let game = a.game();
            if let Some(medic) = game.enemies().iter().find(|e| e.kind == EnemyKind::Medic)
                && !saw_medic
            {
                let buf = render(&a, 80, 24);
                let label = format!("+ {}", medic.word);
                let (x, y) = find(&buf, &label).expect("medic on screen");
                let cell = buf.cell((x, y)).expect("cell");
                assert_eq!(cell.style().fg, Some(Color::LightGreen));
                saw_medic = true;
            }
            if let Some(boss) = game.enemies().iter().find(|e| e.kind == EnemyKind::Boss) {
                let screen = text(&render(&a, 80, 24));
                assert!(
                    screen.contains(&format!("BOSS x{}", boss.words_left)),
                    "{screen}"
                );
                assert!(screen.contains('╔') && screen.contains('╝'));
                assert!(screen.contains(&boss.word), "{screen}");
                assert!(screen.contains("Level 6"), "{screen}");
                assert!(
                    screen.contains("    BOSS"),
                    "boss tag in the header:\n{screen}"
                );
                saw_boss = true;
            }
            if frames.is_multiple_of(6) {
                let word = a
                    .game()
                    .enemies()
                    .iter()
                    .filter(|e| e.kind != EnemyKind::Medic)
                    .min_by(|x, y| x.eta().total_cmp(&y.eta()))
                    .map(|e| e.word.clone());
                if let Some(word) = word {
                    type_word(&mut a, &word);
                }
            }
            frames += 1;
        }
        assert!(saw_boss && saw_medic);
        // Max health has grown with the levels and the bar shows it.
        let screen = text(&render(&a, 80, 24));
        assert!(screen.contains("150/150"), "{screen}");
    }

    #[test]
    fn small_terminals_get_a_message_instead_of_a_mess() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        run(&mut a, 3.0);
        let screen = text(&render(&a, 40, 10));
        assert!(screen.contains("Terminal too small"));
        assert!(screen.contains("need 60x20, have 40x10"));
    }

    #[test]
    fn every_screen_survives_every_size() {
        let mut playing = app();
        press(&mut playing, KeyCode::Enter);
        run(&mut playing, 20.0);
        let mut paused = app();
        press(&mut paused, KeyCode::Enter);
        press(&mut paused, KeyCode::Tab);
        let mut over = app();
        press(&mut over, KeyCode::Enter);
        run(&mut over, 240.0);

        for a in [&app(), &playing, &paused, &over] {
            for (width, height) in [
                (1, 1),
                (2, 50),
                (59, 20),
                (60, 19),
                (60, 20),
                (61, 21),
                (80, 24),
                (200, 60),
                (300, 20),
            ] {
                render(a, width, height);
            }
        }
    }

    // ----- online screens ---------------------------------------------------

    fn online_app() -> (App, crate::app::testing::FakeApi) {
        use crate::online::Online;
        use crate::online::profiles::ProfileStore;
        let api = crate::app::testing::FakeApi::new();
        let bank = WordBank::builtin().expect("built-in word list");
        let setup = crate::app::OnlineSetup {
            online: Some(Online::inline(std::sync::Arc::new(api.clone()))),
            profiles: ProfileStore::in_memory(),
            ranked_bank: bank.clone(),
        };
        (App::new(bank, 7, ScoreStore::in_memory(), setup), api)
    }

    /// Presses a key and lets the app handle whatever it provoked.
    fn act(app: &mut App, code: KeyCode) {
        press(app, code);
        app.tick(0.001);
    }

    /// Moves the title selection to `item` and activates it.
    fn choose(app: &mut App, item: MenuItem) {
        assert_eq!(app.screen(), Screen::Title);
        let position = app.menu().iter().position(|m| *m == item).expect("item");
        while app.menu_index() != position {
            act(app, KeyCode::Down);
        }
        act(app, KeyCode::Enter);
    }

    fn sign_in(app: &mut App, name: &str) {
        choose(app, MenuItem::Daily);
        assert_eq!(app.screen(), Screen::NameEntry);
        for c in name.chars() {
            act(app, KeyCode::Char(c));
        }
        act(app, KeyCode::Enter);
        assert_eq!(app.screen(), Screen::ShowCode);
    }

    #[test]
    fn online_title_lists_the_leaderboard_entries() {
        let (a, _) = online_app();
        let screen = text(&render(&a, 80, 24));
        for label in [
            "> Play <",
            "Daily run (ranked)",
            "Leaderboard",
            "Player: choose a name",
            "Quit",
        ] {
            assert!(screen.contains(label), "{label} missing:\n{screen}");
        }
        // Even at the smallest size the whole menu and the keys are visible.
        let small = text(&render(&a, MIN_WIDTH, MIN_HEIGHT));
        assert!(
            small.contains("> Play <") && small.contains("Quit"),
            "{small}"
        );
        assert!(small.contains("Enter select"), "{small}");
    }

    #[test]
    fn name_entry_and_recovery_code_screens_render() {
        let (mut a, _) = online_app();
        choose(&mut a, MenuItem::Daily);
        for c in "Vl".chars() {
            act(&mut a, KeyCode::Char(c));
        }
        let screen = text(&render(&a, 80, 24));
        assert!(screen.contains("CHOOSE A NAME"), "{screen}");
        assert!(screen.contains("> Name  Vl_"), "{screen}");
        act(&mut a, KeyCode::Enter);
        let screen = text(&render(&a, 80, 24));
        assert!(screen.contains("names are 3 to 16 characters"), "{screen}");

        act(&mut a, KeyCode::Char('a'));
        act(&mut a, KeyCode::Char('d'));
        act(&mut a, KeyCode::Enter);
        let screen = text(&render(&a, 80, 24));
        assert!(screen.contains("WRITE THIS DOWN"), "{screen}");
        assert!(screen.contains("Recovery code for Vlad:"), "{screen}");
        assert!(screen.contains("CODE-VLAD"), "{screen}");

        // Carrying on starts the daily run, marked as such in the header.
        act(&mut a, KeyCode::Enter);
        assert_eq!(a.screen(), Screen::Playing);
        let screen = text(&render(&a, 80, 24));
        assert!(screen.contains("DAILY"), "{screen}");
    }

    #[test]
    fn recover_screen_marks_the_active_field() {
        let (mut a, _) = online_app();
        choose(&mut a, MenuItem::Daily);
        for c in "vlad".chars() {
            act(&mut a, KeyCode::Char(c));
        }
        act(&mut a, KeyCode::Tab);
        for c in "ab-12".chars() {
            act(&mut a, KeyCode::Char(c));
        }
        let screen = text(&render(&a, 80, 24));
        assert!(screen.contains("SIGN IN TO YOUR NAME"), "{screen}");
        assert!(screen.contains("  Name  vlad "), "{screen}");
        assert!(screen.contains("> Code  AB-12_"), "{screen}");
        act(&mut a, KeyCode::Enter);
        let screen = text(&render(&a, 80, 24));
        assert!(
            screen.contains("That name and recovery code do not match"),
            "{screen}"
        );
    }

    #[test]
    fn game_over_shows_what_the_leaderboard_said() {
        let (mut a, api) = online_app();
        sign_in(&mut a, "Vlad");
        act(&mut a, KeyCode::Enter);
        for frame in 0..(30 * 15) {
            a.tick(1.0 / 30.0);
            if frame % 20 == 0 {
                let word = a
                    .game()
                    .enemies()
                    .iter()
                    .min_by(|x, y| x.eta().total_cmp(&y.eta()))
                    .map(|e| e.word.clone());
                if let Some(word) = word {
                    type_word(&mut a, &word);
                }
            }
        }
        run(&mut a, 200.0);
        assert_eq!(a.screen(), Screen::GameOver);
        let screen = text(&render(&a, 80, 24));
        assert!(
            screen.contains("Daily run 2026-11-29: #1 on the leaderboard"),
            "{screen}"
        );
        assert!(screen.contains("Enter play again"));

        // Offline for the next one.
        api.state().offline = true;
        act(&mut a, KeyCode::Enter);
        let screen = text(&render(&a, 80, 24));
        assert_eq!(a.screen(), Screen::Title);
        assert!(screen.contains("> Daily run (ranked) <"), "{screen}");
        assert!(
            screen.contains("Could not reach the leaderboard"),
            "{screen}"
        );
    }

    #[test]
    fn players_and_leaderboard_screens_render() {
        let (mut a, api) = online_app();
        sign_in(&mut a, "Vlad");
        act(&mut a, KeyCode::Enter);
        act(&mut a, KeyCode::Tab);
        act(&mut a, KeyCode::Esc);
        // (That quit flag does not stop the app being drawn in a test.)

        let (mut b, _) = online_app();
        choose(&mut b, MenuItem::Player);
        assert_eq!(b.screen(), Screen::Players);
        let screen = text(&render(&b, 80, 24));
        assert!(screen.contains("PLAYERS ON THIS COMPUTER"), "{screen}");
        assert!(screen.contains("> Add a new name <"), "{screen}");
        assert!(screen.contains("I already have a name"), "{screen}");
        act(&mut b, KeyCode::Esc);

        // An empty board, then one with entries.
        choose(&mut b, MenuItem::Leaderboard);
        assert_eq!(b.screen(), Screen::Leaderboard);
        let screen = text(&render(&b, 80, 24));
        assert!(screen.contains("LEADERBOARD"), "{screen}");
        assert!(screen.contains("[ Today ]"), "{screen}");
        assert!(screen.contains("Nobody has posted a run yet"), "{screen}");
        drop(api);

        let (mut c, server) = online_app();
        for (index, name) in ["Speedy", "Ana"].iter().enumerate() {
            server.state().scores.insert(
                name.to_lowercase(),
                crate::online::TopEntry {
                    rank: 0,
                    name: (*name).to_string(),
                    score: 50_000 - 20_000 * index as u64,
                    level: 12,
                    seconds: 400,
                    wpm: 90,
                    accuracy: 97,
                    date: "2026-11-29".into(),
                },
            );
        }
        choose(&mut c, MenuItem::Leaderboard);
        let screen = text(&render(&c, 80, 24));
        assert!(screen.contains("#1  Speedy"), "{screen}");
        assert!(screen.contains("50,000"), "{screen}");
        assert!(screen.contains("#2  Ana"), "{screen}");
        assert!(screen.contains("6:40"), "{screen}");
        assert!(
            screen.contains("Play the daily run to get on the board."),
            "{screen}"
        );
        act(&mut c, KeyCode::Right);
        let screen = text(&render(&c, 80, 24));
        assert!(screen.contains("[ All time ]"), "{screen}");

        // Every online screen survives the smallest and odd sizes.
        for app in [&b, &c] {
            for (width, height) in [(MIN_WIDTH, MIN_HEIGHT), (61, 21), (200, 60), (10, 4)] {
                render(app, width, height);
            }
        }
    }

    /// Not a check: prints each screen so a human can look at the layout.
    /// `cargo test -p frontend gallery -- --ignored --nocapture`
    #[test]
    #[ignore = "prints screens for eyeballing"]
    fn gallery() {
        let show = |name: &str, a: &App| {
            println!("--- {name} ---\n{}", text(&render(a, 80, 24)));
        };
        let mut a = app();
        show("title", &a);
        press(&mut a, KeyCode::Enter);
        run(&mut a, 1.0);
        show("opening", &a);
        run(&mut a, 11.0);
        let word = a.game().enemies()[0].word.clone();
        let prefix: String = word.chars().take(2).collect();
        type_word(&mut a, &prefix);
        show("playing", &a);
        press(&mut a, KeyCode::Tab);
        show("paused", &a);
        press(&mut a, KeyCode::Tab);
        let mut frames = 0u32;
        let mut shown_boss = false;
        let mut shown_medic = false;
        while a.screen() == Screen::Playing && frames < 30 * 900 {
            a.tick(1.0 / 30.0);
            let boss = a.game().progress().boss_active;
            if boss && a.game().enemies().len() >= 3 && !shown_boss {
                show("boss", &a);
                shown_boss = true;
            }
            if a.game()
                .enemies()
                .iter()
                .any(|e| e.kind == EnemyKind::Medic)
                && !shown_medic
            {
                show("medic", &a);
                shown_medic = true;
            }
            let pace = if boss { 60 } else { 8 };
            if frames < 30 * 260 && frames.is_multiple_of(pace) {
                let word = a
                    .game()
                    .enemies()
                    .iter()
                    .min_by(|x, y| x.eta().total_cmp(&y.eta()))
                    .map(|e| e.word.clone());
                if let Some(word) = word {
                    type_word(&mut a, &word);
                }
            }
            if frames == 30 * 200 {
                show("late game", &a);
            }
            frames += 1;
        }
        show("end", &a);
    }

    #[test]
    fn field_mapping_stays_in_bounds() {
        assert_eq!(row_for(1.0, 10), 0);
        assert_eq!(row_for(0.0, 10), 9);
        assert_eq!(row_for(-5.0, 10), 9);
        assert_eq!(row_for(7.0, 10), 0);
        assert_eq!(row_for(f32::NAN, 10), 0);
        assert_eq!(row_for(0.5, 0), 0);
        assert_eq!(column_for(0.0, 50, 10), 0);
        assert_eq!(column_for(1.0, 50, 10), 40);
        assert_eq!(column_for(2.0, 50, 10), 40);
        assert_eq!(column_for(0.5, 5, 10), 0);
        assert_eq!(column_for(f32::NAN, 50, 10), 20);
    }

    #[test]
    fn digits_are_grouped() {
        assert_eq!(group_digits(0), "0");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1000), "1,000");
        assert_eq!(group_digits(1234567), "1,234,567");
        assert_eq!(group_digits(u64::MAX), "18,446,744,073,709,551,615");
    }
}
