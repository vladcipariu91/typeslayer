//! Recording a run and playing it back.
//!
//! A [`Replay`] is a seed plus every input and the tick it arrived on. Because
//! the game advances in fixed ticks and takes all its randomness from the
//! seed, feeding a replay back through [`verify`] reproduces the run exactly.
//! That is what lets a server trust a score: it never asks the client what the
//! score was, it works it out from the replay with its own copy of the rules.

use std::collections::VecDeque;
use std::fmt;

use crate::balance::{
    BURST_KEYS, BURST_MIN_TICKS, MAX_PLAUSIBLE_WPM, MAX_REPLAY_INPUTS, MAX_REPLAY_TICKS,
    RULES_VERSION,
};
use crate::game::{Game, Input, Phase, Stats};
use crate::words::WordBank;

/// Marks the text format produced by [`Replay::encode`].
const MAGIC: &str = "TSR1";
const BACKSPACE: char = '<';
const CLEAR: char = '!';

/// A complete record of one run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replay {
    /// The [`RULES_VERSION`] the run was played under.
    pub rules_version: u32,
    pub seed: u64,
    /// How many ticks the run lasted.
    pub ticks: u32,
    /// Each input with the number of ticks completed when it arrived, in
    /// order.
    pub inputs: Vec<(u32, Input)>,
}

/// Why a replay was rejected.
#[derive(Debug, Clone, PartialEq)]
pub enum ReplayError {
    /// The text is not a replay at all. `position` is a byte offset.
    Malformed {
        position: usize,
        reason: &'static str,
    },
    /// Recorded under different rules from the ones doing the checking.
    RulesMismatch { expected: u32, found: u32 },
    /// More ticks or inputs than any real run has.
    TooLong,
    /// The replay stops while the run is still going.
    Unfinished,
    /// Playing it back did not reproduce the record: it claims ticks or
    /// inputs that the game would not have recorded.
    Inconsistent,
    /// Faster than a person can type.
    Implausible { wpm: f32 },
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReplayError::Malformed { position, reason } => {
                write!(f, "not a valid replay (byte {position}: {reason})")
            }
            ReplayError::RulesMismatch { expected, found } => write!(
                f,
                "replay is from rules version {found}, expected version {expected}"
            ),
            ReplayError::TooLong => write!(f, "replay is longer than any real run"),
            ReplayError::Unfinished => write!(f, "replay ends before the run does"),
            ReplayError::Inconsistent => {
                write!(f, "replay does not match the run it describes")
            }
            ReplayError::Implausible { wpm } => {
                write!(f, "typing at {wpm:.0} WPM is not humanly possible")
            }
        }
    }
}

impl std::error::Error for ReplayError {}

/// The result of playing a replay back.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Verified {
    /// `Won` or `Lost`; never `Playing`.
    pub outcome: Phase,
    /// The wave the run ended on.
    pub wave: u32,
    pub stats: Stats,
}

impl Replay {
    /// Writes the replay as one line of ASCII.
    ///
    /// Format: `TSR1:<rules>:<seed>:<ticks>:<events>`. Each event is the
    /// number of ticks since the previous event (decimal) followed by one
    /// character: a letter, `<` for Backspace or `!` for Clear. A five-minute
    /// run is a few kilobytes.
    pub fn encode(&self) -> String {
        let mut out = format!(
            "{MAGIC}:{}:{}:{}:",
            self.rules_version, self.seed, self.ticks
        );
        let mut previous = 0u32;
        for &(tick, input) in &self.inputs {
            let symbol = match input {
                Input::Char(c) if c.is_ascii_lowercase() => c,
                Input::Backspace => BACKSPACE,
                Input::Clear => CLEAR,
                // Never recorded by `Game`; nothing sensible to write.
                Input::Char(_) => continue,
            };
            out.push_str(&tick.saturating_sub(previous).to_string());
            out.push(symbol);
            previous = previous.max(tick);
        }
        out
    }

    /// Reads the format written by [`Replay::encode`]. Never panics, whatever
    /// it is given.
    pub fn decode(text: &str) -> Result<Self, ReplayError> {
        let malformed = |position, reason| ReplayError::Malformed { position, reason };

        let mut fields = text.splitn(5, ':');
        let mut offset = 0usize;
        let mut next_field = |reason| {
            let field = fields.next().ok_or(malformed(offset, reason))?;
            let start = offset;
            offset += field.len() + 1;
            Ok::<(usize, &str), ReplayError>((start, field))
        };

        let (start, magic) = next_field("missing header")?;
        if magic != MAGIC {
            return Err(malformed(start, "unknown format"));
        }
        let (start, rules) = next_field("missing rules version")?;
        let rules_version =
            parse_number::<u32>(rules).ok_or(malformed(start, "bad rules version"))?;
        let (start, seed) = next_field("missing seed")?;
        let seed = parse_number::<u64>(seed).ok_or(malformed(start, "bad seed"))?;
        let (start, ticks) = next_field("missing tick count")?;
        let ticks = parse_number::<u32>(ticks).ok_or(malformed(start, "bad tick count"))?;
        let (events_start, events) = next_field("missing events")?;

        if ticks > MAX_REPLAY_TICKS {
            return Err(ReplayError::TooLong);
        }

        let mut inputs = Vec::new();
        let mut tick = 0u32;
        let mut delta: Option<u32> = None;
        for (index, byte) in events.bytes().enumerate() {
            let position = events_start + index;
            if byte.is_ascii_digit() {
                let digit = u32::from(byte - b'0');
                delta = Some(
                    delta
                        .unwrap_or(0)
                        .checked_mul(10)
                        .and_then(|value| value.checked_add(digit))
                        .ok_or(malformed(position, "tick offset too large"))?,
                );
                continue;
            }
            let input = match char::from(byte) {
                c if c.is_ascii_lowercase() => Input::Char(c),
                BACKSPACE => Input::Backspace,
                CLEAR => Input::Clear,
                _ => return Err(malformed(position, "unknown event")),
            };
            let step = delta
                .take()
                .ok_or(malformed(position, "event without a tick offset"))?;
            tick = tick
                .checked_add(step)
                .filter(|tick| *tick <= ticks)
                .ok_or(malformed(position, "event after the end of the run"))?;
            if inputs.len() >= MAX_REPLAY_INPUTS {
                return Err(ReplayError::TooLong);
            }
            inputs.push((tick, input));
        }
        if delta.is_some() {
            return Err(malformed(text.len(), "tick offset without an event"));
        }

        Ok(Replay {
            rules_version,
            seed,
            ticks,
            inputs,
        })
    }
}

/// Parses a plain decimal number: digits only, no sign, no spaces.
fn parse_number<T: std::str::FromStr>(text: &str) -> Option<T> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Plays a replay back and reports how the run really went.
///
/// `bank` must be the word list the run was played with; for ranked play that
/// is always [`WordBank::builtin`]. Fails if the replay is from other rules,
/// is not a finished run, contains anything the game would not have recorded,
/// or shows typing no person could manage.
pub fn verify(bank: &WordBank, replay: &Replay) -> Result<Verified, ReplayError> {
    if replay.rules_version != RULES_VERSION {
        return Err(ReplayError::RulesMismatch {
            expected: RULES_VERSION,
            found: replay.rules_version,
        });
    }
    if replay.ticks > MAX_REPLAY_TICKS || replay.inputs.len() > MAX_REPLAY_INPUTS {
        return Err(ReplayError::TooLong);
    }

    let mut game = Game::new(bank.clone(), replay.seed);
    let mut pending = replay.inputs.iter().peekable();
    // Ticks of the most recent correct keystrokes, to spot inhuman bursts.
    let mut recent_hits: VecDeque<u32> = VecDeque::with_capacity(BURST_KEYS);
    let mut burst = false;

    // An input stamped `t` arrived after `t` ticks had run, so it is applied
    // before tick `t` (0-based) is simulated; inputs stamped with the final
    // count come after the last tick.
    for tick in 0..=replay.ticks {
        while let Some(&&(at, input)) = pending.peek() {
            if at > tick {
                break;
            }
            pending.next();
            let before = game.stats().correct_keystrokes;
            game.handle_input(input);
            if game.stats().correct_keystrokes > before {
                if recent_hits.len() == BURST_KEYS {
                    recent_hits.pop_front();
                }
                recent_hits.push_back(tick);
                if recent_hits.len() == BURST_KEYS
                    && let Some(&oldest) = recent_hits.front()
                    && tick - oldest < BURST_MIN_TICKS
                {
                    burst = true;
                }
            }
        }
        if tick < replay.ticks {
            game.tick();
        }
    }

    if game.phase() == Phase::Playing {
        return Err(ReplayError::Unfinished);
    }
    // Replaying must give back exactly what was submitted. Padding ticks after
    // the run ended, or inputs the game ignored, both fail here.
    if game.replay().as_ref() != Some(replay) {
        return Err(ReplayError::Inconsistent);
    }
    let stats = *game.stats();
    if burst || stats.wpm() > MAX_PLAUSIBLE_WPM {
        return Err(ReplayError::Implausible { wpm: stats.wpm() });
    }
    Ok(Verified {
        outcome: game.phase(),
        wave: game.wave().number,
        stats,
    })
}

#[cfg(test)]
mod tests {
    use rand::RngExt;

    use super::*;
    use crate::balance::TICK_SECONDS;
    use crate::seeded_rng;
    use crate::sim::{Bot, BotProfile};

    fn bank() -> WordBank {
        WordBank::builtin().expect("built-in word list")
    }

    /// Plays a whole bot run and returns the finished game.
    fn play(seed: u64, wpm: f32, accuracy: f32) -> Game {
        let mut game = Game::new(bank(), seed);
        let mut bot = Bot::new(BotProfile::new(wpm, accuracy), seed + 1);
        while game.phase() == Phase::Playing && game.ticks() < MAX_REPLAY_TICKS {
            bot.act(&mut game, TICK_SECONDS);
            game.tick();
        }
        assert_ne!(game.phase(), Phase::Playing);
        game
    }

    fn replay_of(game: &Game) -> Replay {
        game.replay().expect("a complete record")
    }

    #[test]
    fn a_win_and_a_loss_replay_to_the_same_result() {
        let bank = bank();
        for (seed, wpm, expected) in [(3, 110.0, Phase::Won), (4, 25.0, Phase::Lost)] {
            let game = play(seed, wpm, 0.95);
            assert_eq!(game.phase(), expected);
            let verified = verify(&bank, &replay_of(&game)).expect("valid replay");
            assert_eq!(verified.outcome, expected);
            assert_eq!(verified.wave, game.wave().number);
            assert_eq!(verified.stats, *game.stats(), "seed {seed}");
        }
    }

    #[test]
    fn replays_survive_a_round_trip_through_text() {
        let game = play(7, 80.0, 0.93);
        let replay = replay_of(&game);
        assert!(replay.inputs.iter().any(|(_, i)| *i == Input::Backspace));
        let text = replay.encode();
        assert!(text.starts_with("TSR1:1:7:"), "{}", &text[..20]);
        assert!(text.is_ascii());
        assert!(text.len() < 16_000, "{} bytes", text.len());
        assert_eq!(Replay::decode(&text), Ok(replay));
    }

    #[test]
    fn the_caller_frame_rate_does_not_change_the_run() {
        // Drive one game through `update` with ragged frame times, as a real
        // frontend does, then check its replay reproduces it tick for tick.
        let mut rng = seeded_rng(99);
        let mut game = Game::new(bank(), 21);
        let mut bot = Bot::new(BotProfile::new(70.0, 0.95), 5);
        while game.phase() == Phase::Playing {
            let dt: f32 = rng.random_range(0.001..0.09);
            bot.act(&mut game, dt);
            game.update(dt);
        }
        let verified = verify(&bank(), &replay_of(&game)).expect("valid replay");
        assert_eq!(verified.stats, *game.stats());
        assert_eq!(verified.outcome, game.phase());
    }

    #[test]
    fn inputs_that_do_nothing_are_not_recorded() {
        let mut game = Game::new(bank(), 1);
        for input in [
            Input::Char('a'),
            Input::Char('7'),
            Input::Backspace,
            Input::Clear,
        ] {
            game.handle_input(input);
        }
        assert_eq!(replay_of(&game).inputs, []);

        // Let the first enemy out, then type its first letter in upper case.
        while game.enemies().is_empty() {
            game.tick();
        }
        let first = game.enemies()[0].word.chars().next().expect("a letter");
        game.handle_input(Input::Char(first.to_ascii_uppercase()));
        game.handle_input(Input::Char(' '));
        assert_eq!(
            replay_of(&game).inputs,
            [(game.ticks(), Input::Char(first))]
        );
    }

    #[test]
    fn an_unfinished_run_is_rejected() {
        let mut game = Game::new(bank(), 1);
        for _ in 0..600 {
            game.tick();
        }
        assert_eq!(
            verify(&bank(), &replay_of(&game)),
            Err(ReplayError::Unfinished)
        );
    }

    #[test]
    fn padding_and_junk_are_rejected() {
        let bank = bank();
        let honest = replay_of(&play(4, 25.0, 0.95));
        assert!(verify(&bank, &honest).is_ok());

        let mut padded = honest.clone();
        padded.ticks += 100;
        assert_eq!(verify(&bank, &padded), Err(ReplayError::Inconsistent));

        let mut trailing = honest.clone();
        trailing.inputs.push((honest.ticks, Input::Char('a')));
        assert_eq!(verify(&bank, &trailing), Err(ReplayError::Inconsistent));

        let mut noise = honest.clone();
        noise.inputs.insert(0, (0, Input::Backspace));
        assert_eq!(verify(&bank, &noise), Err(ReplayError::Inconsistent));

        let mut cut_short = honest.clone();
        cut_short.ticks /= 2;
        cut_short
            .inputs
            .retain(|(tick, _)| *tick <= cut_short.ticks);
        assert_eq!(verify(&bank, &cut_short), Err(ReplayError::Unfinished));
    }

    #[test]
    fn editing_a_replay_changes_the_score_it_earns_not_the_rules() {
        // Dropping the kills from a winning run does not keep the win: the
        // server recomputes everything, so the edited run simply loses.
        let bank = bank();
        let won = play(3, 110.0, 0.95);
        let mut edited = replay_of(&won);
        edited.inputs.truncate(40);
        edited.ticks = MAX_REPLAY_TICKS;
        // Not a record the game would produce (it runs past its own end).
        assert_eq!(verify(&bank, &edited), Err(ReplayError::Inconsistent));
    }

    #[test]
    fn other_rule_versions_and_oversized_replays_are_rejected() {
        let bank = bank();
        let mut replay = replay_of(&play(4, 25.0, 0.95));
        replay.rules_version = RULES_VERSION + 1;
        assert_eq!(
            verify(&bank, &replay),
            Err(ReplayError::RulesMismatch {
                expected: RULES_VERSION,
                found: RULES_VERSION + 1
            })
        );

        replay.rules_version = RULES_VERSION;
        replay.ticks = MAX_REPLAY_TICKS + 1;
        assert_eq!(verify(&bank, &replay), Err(ReplayError::TooLong));
        assert_eq!(
            Replay::decode(&format!("TSR1:1:1:{}:", MAX_REPLAY_TICKS + 1)),
            Err(ReplayError::TooLong)
        );
        let flood = format!("TSR1:1:1:10:{}", "0a".repeat(MAX_REPLAY_INPUTS + 1));
        assert_eq!(Replay::decode(&flood), Err(ReplayError::TooLong));
    }

    #[test]
    fn machine_speed_typing_is_rejected() {
        let bank = bank();
        let fast_human = play(9, 150.0, 0.97);
        assert!(verify(&bank, &replay_of(&fast_human)).is_ok());

        let machine = play(9, 900.0, 1.0);
        assert!(matches!(
            verify(&bank, &replay_of(&machine)),
            Err(ReplayError::Implausible { .. })
        ));
    }

    #[test]
    fn malformed_text_reports_where() {
        let cases = [
            ("", 0),
            ("nonsense", 0),
            ("TSR2:1:1:1:", 0),
            ("TSR1:x:1:1:", 5),
            ("TSR1:1:-1:1:", 7),
            ("TSR1:1:1:+5:", 9),
            ("TSR1:1:1:10:5?", 13),
            ("TSR1:1:1:10:a", 12),
            ("TSR1:1:1:10:11a", 14),
            ("TSR1:1:1:10:5a9", 15),
            ("TSR1:1:1:10:99999999999a", 21),
        ];
        for (text, expected) in cases {
            match Replay::decode(text) {
                Err(ReplayError::Malformed { position, .. }) => {
                    assert_eq!(position, expected, "{text:?}");
                }
                other => panic!("{text:?} gave {other:?}"),
            }
        }
        assert!(Replay::decode("TSR1:1:1").is_err());
        assert_eq!(
            Replay::decode("TSR1:1:42:10:3a0b7<0!"),
            Ok(Replay {
                rules_version: 1,
                seed: 42,
                ticks: 10,
                inputs: vec![
                    (3, Input::Char('a')),
                    (3, Input::Char('b')),
                    (10, Input::Backspace),
                    (10, Input::Clear),
                ],
            })
        );
    }

    #[test]
    fn random_bytes_never_panic_the_decoder_or_verifier() {
        let bank = bank();
        let alphabet: Vec<char> = "TSR1:0123456789az<!x- \u{e9}\n".chars().collect();
        let mut rng = seeded_rng(5);
        for _ in 0..3000 {
            let length = rng.random_range(0..60);
            let mut text: String = (0..length)
                .map(|_| alphabet[rng.random_range(0..alphabet.len())])
                .collect();
            if rng.random_bool(0.5) {
                text.insert_str(0, "TSR1:1:7:400:");
            }
            if let Ok(replay) = Replay::decode(&text) {
                let _ = verify(&bank, &replay);
            }
        }
    }

    #[test]
    fn errors_have_readable_messages() {
        let errors = [
            ReplayError::Malformed {
                position: 3,
                reason: "bad seed",
            },
            ReplayError::RulesMismatch {
                expected: 1,
                found: 2,
            },
            ReplayError::TooLong,
            ReplayError::Unfinished,
            ReplayError::Inconsistent,
            ReplayError::Implausible { wpm: 912.4 },
        ];
        for error in errors {
            assert!(!error.to_string().is_empty());
        }
    }
}
