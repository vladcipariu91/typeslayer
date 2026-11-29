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
