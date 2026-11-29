# Progress

Read this and DECISIONS.md first when resuming.

## Done

- [x] Baseline commit of the workspace split (branch `finish-game`).
- [x] Step 1: `WordListError` with line numbers, `WordBank` parser, 1809-word
  embedded list, every panic site in the old turn-based code removed.

- [x] Step 2: real-time core: `Game::new(bank, seed)`, `update(dt)`,
  `handle_input`, `drain_events`, wave spawning, seeded Xoshiro256++.
- [x] Step 3: seven enemy kinds (Grunt, Runner, Brute, Lurker, Splitter, Shard,
  Boss), boss with word queue, knockback and minions, score, combo, WPM,
  accuracy. Steps 2 and 3 were written together and share one commit.
- [x] `sim` module: a bot typist for headless runs.

- [x] Step 4: 36 core unit tests plus `typeslayer-core/tests/full_run.rs`
  (seeded win, seeded loss, reproducibility, garbage-input fuzz).

- [x] Step 5: ratatui frontend (`frontend` crate, binary `typeslayer`): title,
  playing, pause, game-over and victory screens; typed-prefix highlighting;
  high-score file; `--seed`, `--words`, `--scores`, `--no-scores`,
  `--simulate`. Render tests on `TestBackend`, file and binary tests in
  `frontend/tests/files.rs`. Also driven through a real pseudo-terminal by
  hand: start, type, pause, quit, Ctrl+C, game over, tiny window, and a panic
  inside the TUI all leave the terminal restored.

- [x] Step 6: balance pass with `--simulate`. Boss retuned; table and
  reasoning in DECISIONS.md; regression test `balance_targets_hold`.

## Next

- [ ] Step 7: README.

## Known issues

