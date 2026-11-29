# Progress

Read this and DECISIONS.md first when resuming.

## Status

The single-player game is complete and playable (`cargo run --release -p
frontend`). Two things have happened since the first finished version:

1. **Gameplay v2** (done): no rounds, endless run with rising difficulty,
   levels every 30 s that raise max HP, Medics carrying healing words,
   recurring bosses. See "Gameplay v2" in DECISIONS.md.
2. **Online leaderboard** (in progress, branch `leaderboard`). See "Online
   leaderboard" in DECISIONS.md for the design.

`cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D
warnings` and `cargo test --workspace` all pass.

### Leaderboard progress

- [x] Core: fixed 60 Hz tick, input recording, `replay::verify`.
- [x] `typeslayer-wasm`: the verifier as a WebAssembly module.
- [x] Server (`server/`): register / recover names, daily seed, submit, top
  scores, Firestore storage and rules. 35 tests, plus 10 against the Firestore
  emulator.
- [x] Game: HTTP client, local profiles, daily run, submission with retries.
- [x] Game: menu, name entry, recovery, players and leaderboard screens.
- [x] End to end: the real binary against `npm run dev`, driven through a
  pseudo-terminal (register, play the daily run, submit, appear on the board,
  second launch remembers the name, `--offline` hides it all).
- [ ] **Not deployed.** There is no Firebase project yet. Creating one,
  switching it to the paid plan, signing in and deploying need the author's
  Google account: steps in `server/README.md`. Until the address is in
  `frontend/api-url.txt` the game is local only.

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

- The server has never run on real Firebase, only locally and against the
  Firestore emulator. The first real deployment may turn up configuration
  details (region, permissions, cold-start time) that the emulator does not.
- A submission that fails three times is dropped, not kept for later.
- The leaderboard screens have been checked as rendered text, not by eye.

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
