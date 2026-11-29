# Progress

Read this and DECISIONS.md first when resuming.

## Done

- [x] Baseline commit of the workspace split (branch `finish-game`).
- [x] Step 1: `WordListError` with line numbers, `WordBank` parser, 1809-word
  embedded list, every panic site in the old turn-based code removed.

## Next

- [ ] Step 2: real-time core (`Game`, `update(dt)`, input, spawning, waves, seeded RNG).
- [ ] Step 3: enemy behaviours, boss, scoring, combo.
- [ ] Step 4: core unit tests and headless full-run tests (win and loss).
- [ ] Step 5: ratatui frontend and TestBackend render tests.
- [ ] Step 6: balance pass with the headless simulation.
- [ ] Step 7: README.

## Known issues

- The frontend is still the old stdin loop; it is replaced in step 5.
