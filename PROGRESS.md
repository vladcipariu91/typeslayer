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

## Next

- [ ] Step 5: ratatui frontend and TestBackend render tests.
- [ ] Step 6: balance pass with the headless simulation.
- [ ] Step 7: README.

## Known issues

- The frontend is a placeholder that prints one simulated run; the real TUI
  arrives in step 5.
- Balance is untuned: a 60 WPM bot currently wins every run (step 6).
