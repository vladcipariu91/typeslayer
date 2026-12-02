# Progress

Read this and DECISIONS.md first when resuming.

## Status

The single-player game is complete and playable (`cargo run --release -p
frontend`). Since the first finished version:

1. **Gameplay v2** (done): no rounds, endless run with rising difficulty,
   levels every 30 s that raise max HP, Medics carrying healing words,
   recurring bosses. See "Gameplay v2" in DECISIONS.md.
2. **Leaderboard** (built, not yet live): hosted in the GitHub repository
   itself. A first version on Firebase was built and then replaced when the
   author chose to open-source the project and avoid a paid plan. See
   "Leaderboard v2" in DECISIONS.md.

All work since the first version is on the `leaderboard` branch, unpushed.

### Leaderboard progress

- [x] Core: fixed 60 Hz tick, input recording, `replay::verify`, dates and
  `ranked_seed(date, login)`.
- [x] `typeslayer-board`: board file format, submission checking, the
  `typeslayer-board submit` tool. Unit tests plus tests that run the real
  binary.
- [x] `.github/workflows/leaderboard.yml`: runs the tool on each `score:`
  issue, commits the result, comments and closes.
- [x] Game: GitHub sign-in through `gh`, daily run on the player's seed,
  submission as an issue with retries, leaderboard screen.
- [ ] **Never run on GitHub.** The workflow has not executed once: that needs
  the branch pushed to `main` and a real issue. First real run may turn up
  mistakes that local tests cannot (permissions, the runner's Rust version,
  `gh` behaviour).
- [ ] **The repository is private.** Other people can only submit or view
  once it is public. That is the author's decision.
- [ ] Release builds for macOS, Linux and Windows.
- [ ] The Claude Code plugin.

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

Finish the leaderboard list above. Ideas deliberately left out so far:

- Upgrades or a shop.
- Pausing automatically when the terminal loses focus.
- Sound.
- Prebuilt downloads per operating system for itch.io.

## Known issues and unverified points

- The leaderboard workflow has never run on GitHub (see above).
- The real game binary was not driven end to end against the GitHub flow: the
  machine kept sleeping during the attempt. The same path is covered piecewise
  by tests (the game against a fake `gh`, the app against the real checker,
  the checker binary on generated submissions).
- A submission that fails three times is dropped, not kept for later.
- The leaderboard screen has been checked as rendered text, not by eye.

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
