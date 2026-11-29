//! Drawing. Everything here is a pure function of [`App`]: it reads state and
//! writes cells, nothing else.

use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};
use typeslayer_core::{Enemy, EnemyKind};

use crate::app::{App, Screen};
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
        Screen::GameOver => draw_summary(frame, area, app, false),
        Screen::Victory => draw_summary(frame, area, app, true),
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
    let mut lines: Vec<Line> = LOGO
        .iter()
        .map(|row| Line::styled(*row, Style::new().fg(Color::LightRed)))
        .collect();
    lines.push(Line::default());
    lines.push(Line::from(
        "Words march on you. Type them before they arrive.",
    ));
    lines.push(Line::default());

    let entries = app.scores().board().entries();
    if entries.is_empty() {
        lines.push(Line::styled("No high scores yet.", DIM));
    } else {
        lines.push(Line::styled(
            "HIGH SCORES",
            Style::new().add_modifier(Modifier::BOLD),
        ));
        // Leave room for the logo and footer on short terminals.
        let room = usize::from(area.height.saturating_sub(17)).clamp(1, entries.len());
        for (rank, entry) in entries.iter().take(room).enumerate() {
            lines.push(score_line(rank, entry, false));
        }
    }
    if let Some(notice) = app.notice() {
        lines.push(Line::default());
        lines.push(Line::styled(
            notice.to_string(),
            Style::new().fg(Color::Red),
        ));
    }
    lines.push(Line::default());
    lines.push(keys_line(&[("Enter", "start"), ("Esc", "quit")]));

    draw_centered_page(frame, area, lines, Color::DarkGray);
}

fn score_line(rank: usize, entry: &ScoreEntry, highlight: bool) -> Line<'static> {
    let text = format!(
        "{:>2}. {:>9}   wave {:>2}   {:>3} wpm   {:>3}%   {}",
        rank + 1,
        group_digits(entry.score),
        entry.wave,
        entry.wpm,
        entry.accuracy,
        if entry.won { "won " } else { "lost" },
    );
    let style = if highlight {
        Style::new().fg(Color::Yellow).add_modifier(Modifier::BOLD)
    } else if entry.won {
        Style::new().fg(Color::Green)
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

fn draw_summary(frame: &mut Frame, area: Rect, app: &App, won: bool) {
    let game = app.game();
    let stats = game.stats();
    let wave = game.wave();
    let (headline, colour) = if won {
        ("V I C T O R Y", Color::Green)
    } else {
        ("Y O U   W E R E   O V E R R U N", Color::Red)
    };
    let seconds = stats.elapsed.max(0.0) as u32;
    let rows = [
        ("Score", group_digits(stats.score)),
        (
            "Wave",
            if won {
                format!("{0} / {0}", wave.total)
            } else {
                format!("{} / {}", wave.number, wave.total)
            },
        ),
        ("Kills", stats.kills.to_string()),
        ("Best combo", stats.max_combo.to_string()),
        ("Speed", format!("{:.0} WPM", stats.wpm())),
        ("Accuracy", format!("{:.0}%", stats.accuracy() * 100.0)),
        ("Time", format!("{}:{:02}", seconds / 60, seconds % 60)),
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
    let wave = game.wave();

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
    let wave_text = if wave.boss {
        Span::styled(
            "BOSS",
            Style::new()
                .fg(Color::LightRed)
                .add_modifier(Modifier::BOLD),
        )
    } else {
        Span::raw(format!("Wave {}/{}", wave.number, wave.total))
    };
    let top = Line::from(vec![
        Span::raw(" HP "),
        Span::styled("█".repeat(filled), Style::new().fg(hp_colour)),
        Span::styled("░".repeat(HP_BAR_WIDTH - filled), DIM),
        Span::raw(format!(" {:>3}/{}", player.hp.max(0), player.max_hp)),
        Span::raw("    "),
        wave_text,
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

    let message = match (app.banner(), game.wave().intermission) {
        (Some(banner), _) => Some(banner.text.clone()),
        (None, Some(seconds)) if game.wave().boss => {
            Some(format!("The boss arrives in {:.0}", seconds.ceil()))
        }
        (None, Some(seconds)) => Some(format!(
            "Wave {} in {:.0}",
            game.wave().number,
            seconds.ceil()
        )),
        (None, None) => None,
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
        EnemyKind::Splitter => "+ ",
        EnemyKind::Shard => ". ",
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
    if enemy.eta() < DANGER_ETA {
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
        App::new(bank, 7, ScoreStore::in_memory())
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
        assert!(screen.contains("Enter start"));
        assert!(screen.contains("Esc quit"));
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
        assert!(screen.contains("lost"), "{screen}");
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
        assert!(screen.contains("Wave 1/10"));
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
            "Wave",
            "Kills",
            "Best combo",
            "Speed",
            "Accuracy",
            "Time",
            "Seed",
        ] {
            assert!(screen.contains(label), "{label} missing");
        }
        assert!(screen.contains("New high score: #1"));
        assert!(screen.contains("Enter play again"));
        assert!(screen.contains("100%"));
    }

    #[test]
    fn boss_and_victory_screens_render() {
        let mut a = app();
        press(&mut a, KeyCode::Enter);
        let mut saw_boss = false;
        let mut frames = 0u32;
        while a.screen() == Screen::Playing && frames < 30 * 900 {
            a.tick(1.0 / 30.0);
            if a.game().wave().boss && a.game().wave().intermission.is_none() && !saw_boss {
                let buf = render(&a, 80, 24);
                let screen = text(&buf);
                let label = format!("BOSS x{}", typeslayer_core::balance::BOSS_WORDS);
                assert!(screen.contains(&label), "{screen}");
                assert!(screen.contains('╔') && screen.contains('╝'));
                let boss_word = a.game().enemies()[0].word.clone();
                assert!(screen.contains(&boss_word), "{screen}");
                saw_boss = true;
            }
            if frames.is_multiple_of(6) {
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
            frames += 1;
        }
        assert!(saw_boss);
        assert_eq!(a.screen(), Screen::Victory);
        let screen = text(&render(&a, 80, 24));
        assert!(screen.contains("V I C T O R Y"), "{screen}");
        assert!(screen.contains("10 / 10"));
        assert!(screen.contains("New high score: #1"));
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
        show("intermission", &a);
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
        while a.screen() == Screen::Playing && frames < 30 * 900 {
            a.tick(1.0 / 30.0);
            let minions = a.game().enemies().len() >= 2;
            if a.game().wave().boss && minions && !shown_boss {
                show("boss", &a);
                shown_boss = true;
            }
            let pace = if a.game().wave().boss { 90 } else { 8 };
            if frames.is_multiple_of(pace) {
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
