# Decisions

Calls made while finishing Typeslayer without asking. Newest at the bottom.

## Process

- **Work happens on the `finish-game` branch.** `main` is left at the last
  commit the author made; merge with `git merge finish-game` (fast-forward).
- **Brainstorming / design-interview skills were skipped** because the brief
  says not to ask questions.

## Dependencies

- `rand` is used with `default-features = false`. That drops OS entropy and the
  thread RNG, so core cannot reach for hidden randomness and builds for any
  target. The generator is `rand::rngs::Xoshiro256PlusPlus`, a named algorithm
  with a fixed output stream, seeded with `seed_from_u64`.
- `crossterm` is used through ratatui's re-export (`ratatui::crossterm`) rather
  than as a separate dependency line, so the two can never disagree on version.
- No other crates.

## Word lists

- File format: `[easy]` / `[medium]` / `[hard]` headers, whitespace-separated
  words, `#` comments. Only a-z, 2 to 24 letters, lower-cased on load.
- Parsing is strict: a duplicate word, an unknown header or an empty tier is an
  error with a line number, not a silent skip. A typo in an override file
  should be reported, not hidden.
- An override file replaces the whole built-in list; it must define all three
  tiers.
- `WordBank::builtin()` returns a `Result` instead of unwrapping. A test proves
  the embedded list parses.

## Game rules

- **Field model.** Core uses normalised coordinates: `distance` runs from 1.0
  (spawn) to 0.0 (the player) and `lane` from 0.0 to 1.0 across. A frontend
  maps these to cells or pixels; core knows nothing about screen size.
- **Typing model.** There is one typed buffer. A letter is accepted only if
  the buffer plus that letter is still a prefix of some enemy's word;
  otherwise it is rejected, counted as a mistake and breaks the combo. The
  buffer therefore never holds junk, and Backspace exists to change target.
  Completing a word hits the closest enemy carrying it and clears the buffer.
  Chosen over "accept everything, make the player backspace out" because in a
  real-time game that punishes a slip twice.
- **Unambiguous words.** A new enemy's word is never a prefix of (or prefixed
  by) a live word, and where possible starts with a letter no live enemy uses.
  With a tiny override list this degrades gracefully instead of stalling.
- **Enemy kinds are an enum, not a trait.** The set is closed, the data is
  identical, and the behaviour differences are a few `match` arms.
- **Run shape.** 9 normal waves plus a boss wave. A wave spawns on a timed
  schedule (about 24 s) regardless of how fast the player kills, so a full run
  is about five minutes for anyone who survives it.
- **Boss.** Ten hard words, knocked back a little by each one, summons a
  minion every 4 s (at most 3 alive). If it arrives the run ends whatever the
  player's health.
- **Healing.** +10 HP when a wave is cleared. No between-wave upgrades or
  shops: not in the brief, and they would need their own balance pass.
- **Long frames.** `update` clamps `dt` to 0.1 s. A stalled terminal slows the
  game instead of teleporting enemies onto the player.
- **Pause lives in the frontend.** Core has no pause state; a paused frontend
  simply stops calling `update` and `handle_input`.
- **Steps 2 and 3 share one commit.** The enemy kinds, boss and scoring are
  woven through the same update loop; splitting them would have meant
  committing a deliberately crippled intermediate.

## Frontend

- **Crate layout.** `frontend` is a library plus a thin `main.rs`, so the app
  state, drawing and score code can be tested without a terminal. The package
  keeps the name `frontend` (so `cargo run -p frontend` works); the binary is
  named `typeslayer` through a `[[bin]]` section.
- **ratatui features.** Default features are off; only `crossterm` is enabled.
  The game needs no calendar widget, macros or layout cache.
- **Esc.** The brief says "Esc to quit". In a permadeath game an accidental
  Esc should not end a run, so Esc (or Tab) pauses during play and Esc quits
  from the pause, title and end screens. Two presses quit from mid-game.
  Ctrl+C quits immediately from anywhere.
- **Letters never trigger menu actions** outside the title screen. Someone
  typing "quest" as they die must not quit the game with the `q`. End screens
  also ignore all keys for 0.6 s.
- **Pausing hides the words**, so pause cannot be used to read ahead.
- **A window smaller than 60x20 pauses the run** and shows a message, rather
  than letting the game play on unseen.
- **30 frames per second.** Movement is quantised to character cells anyway.
- **High-score file location.** `TYPESLAYER_SCORES` or `--scores` if given;
  otherwise `~/Library/Application Support/typeslayer/scores.txt` on macOS,
  `%APPDATA%\typeslayer\scores.txt` on Windows, and
  `$XDG_DATA_HOME/typeslayer/scores.txt` (default `~/.local/share`) elsewhere.
  A per-user location was chosen over the current directory so the table
  follows the player rather than wherever the binary was launched. If none can
  be worked out, scores are kept in memory for the session.
- **Score file format** is plain text, one run per line. Unreadable lines are
  skipped and a write failure is shown on the end screen; neither stops the
  game. Runs that score zero are not recorded. No player names: one local
  player.
- **A wave counts as cleared when its last enemy is gone**, whether killed or
  arrived, so the wave bonus and heal reward surviving, not perfection.
- **`--simulate`** lives in the frontend (it prints), using the pure bot from
  core. It is how the balance numbers below were measured.
- **No automated test launches the interactive game.** Under `cargo test` the
  binary would grab the developer's real terminal. Interactive behaviour was
  checked through a pseudo-terminal script instead (not committed).
