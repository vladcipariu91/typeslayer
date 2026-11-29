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
