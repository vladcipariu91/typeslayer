# Progress

Read this and DECISIONS.md first when resuming.

## Status

Finished. `cargo run --release -p frontend` plays a complete game from the
title screen to game over or victory. `cargo fmt --all --check`,
`cargo clippy --workspace --all-targets -- -D warnings` and
`cargo test --workspace` all pass (92 tests, 1 ignored screen gallery).

The work was done on the `finish-game` branch and fast-forwarded into `main`.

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

Nothing outstanding from the brief. Ideas that were deliberately left out:

- Between-wave upgrades or a shop.
- Pausing automatically when the terminal loses focus.
- Sound.

## Known issues and unverified points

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
