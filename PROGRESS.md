# Progress

Read this and DECISIONS.md first when resuming.

## Status

The game is complete and playable (`cargo run --release -p frontend`), with no
network features. `cargo fmt --all --check`, `cargo clippy --workspace
--all-targets -- -D warnings` and `cargo test --workspace` all pass.

Since the first finished version:

1. **Gameplay v2** (done): no rounds, endless run with rising difficulty,
   levels every 30 s that raise max HP, Medics carrying healing words,
   recurring bosses. See "Gameplay v2" in DECISIONS.md.
2. **Leaderboard: built twice, then removed** at the author's request
   (2026-12-02). See "Leaderboard removed" in DECISIONS.md for what went, what
   stayed and which commits hold the old code.

All of this is on the `leaderboard` branch, unpushed. The branch name is now
misleading; it holds the gameplay changes too.

## Done

- [x] Baseline commit of the workspace split.
- [x] Step 1: `WordListError` with line numbers, `WordBank` parser, 1,809-word
  embedded list, every panic site in the old turn-based code removed.
- [x] Step 2: real-time core: `Game::new(bank, seed)`, `update(dt)`,
  `handle_input`, `drain_events`, wave spawning, seeded Xoshiro256++.
- [x] Step 3: seven enemy kinds (Grunt, Runner, Brute, Lurker, Splitter, Shard,
  Boss), boss with word queue, knockback and minions, score, combo, WPM,
  accuracy. Steps 2 and 3 share one commit.
- [x] `sim` module: a bot typist for headless runs.
- [x] Step 4: core unit tests plus `typeslayer-core/tests/full_run.rs`
  (seeded win, seeded loss, reproducibility, garbage-input fuzz).
- [x] Step 5: ratatui frontend (binary `typeslayer`): title, playing, pause,
  game-over and victory screens; typed-prefix highlighting; high-score file;
  `--seed`, `--words`, `--scores`, `--no-scores`, `--simulate`. Render tests on
  `TestBackend`; file and binary tests in `frontend/tests/files.rs`.
- [x] Step 6: balance pass with `--simulate`. Boss retuned; table and reasoning
  in DECISIONS.md; regression test `balance_targets_hold`.
- [x] Step 7: README.

## Next

Nothing in progress. Ideas deliberately left out so far:

- Upgrades or a shop.
- Pausing automatically when the terminal loses focus.
- Sound.
- Prebuilt downloads per operating system.
- A leaderboard (see DECISIONS.md) and a Claude Code plugin.

## Known issues and unverified points

- Gameplay v2 has not been played by a person: levels, Medics and recurring
  bosses are judged from bot runs and rendered frames only.

- Not played by a human. Feel, readability at speed, and whether the colours
  work on a light terminal theme have only been judged from rendered frames
  and bot runs.
- The balance figures come from a bot with perfect target choice; a person at
  the same typing speed will find it harder.
- Only run on macOS. The Windows and Linux score-file paths and the Windows
  key-release filtering are written to the documented behaviour of crossterm
  but were not exercised.
- Terminal restore was checked through a pseudo-terminal for normal quit,
  Ctrl+C, and a panic. Being killed by SIGKILL or SIGTERM, or closing the
  terminal window, bypasses the restore; `reset` fixes the shell if that
  happens.
- Enemy markers and the boss box assume a font where box-drawing characters
  are one cell wide (true of every common terminal font).
