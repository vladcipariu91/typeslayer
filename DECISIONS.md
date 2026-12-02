# Decisions

Calls made while finishing Typeslayer without asking. Newest at the bottom.

## Process

- **Work happened on the `finish-game` branch** so `main` stayed at the
  author's last commit until they approved; it has since been fast-forwarded
  into `main`.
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
- **Boss.** Twelve hard words, knocked back a little by each one, summons a
  minion every 2.8 s (at most 3 alive). If it arrives the run ends whatever
  the player's health, so the fight is a race.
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

## Balance

Measured with `typeslayer --simulate --runs 500 --accuracy 95` (seeds 1..501).
The bot always targets the most urgent enemy and needs 0.25 s to find a new
target, so a human at the same speed will do somewhat worse.

| Bot WPM | Wins  | Lasts 3 min | Median run | Usually ends on |
|--------:|------:|------------:|-----------:|-----------------|
|      20 |    0% |          0% |       2:31 | wave 4-5        |
|      30 |    0% |         59% |       3:02 | wave 6          |
|      40 |    0% |         88% |       3:31 | wave 7          |
|      50 |    0% |        100% |       4:10 | wave 8-9        |
|      55 |    3% |        100% |       4:29 | wave 9          |
|      60 |   45% |        100% |       5:05 | boss            |
|      65 |   88% |        100% |       5:00 | boss (won)      |
|      70 |   98% |        100% |       4:54 | boss (won)      |
|      80 |  100% |        100% |       4:42 | boss (won)      |

- **Reading of the target.** "A 60 WPM player with 95% accuracy should usually
  survive 3 to 5 minutes" is taken to mean: such a player reliably reaches the
  late game, and their run ends, one way or the other, somewhere between three
  and a little over five minutes. All 500 runs at 60 WPM lasted between 3:40
  and 5:23. Winning is roughly a coin flip for the bot at that speed and close
  to certain from 70 WPM.
- **What changed in the pass.** The waves were already in range. The boss was
  not: nobody who reached it ever lost. It went from 10 words, an 80 s crossing
  and a minion every 4 s to 12 words, a 28 s crossing and a minion every 2.8 s,
  which makes it the hardest part of the run instead of a victory lap.
- **Not changed.** Slow typists get a gentle first three minutes (30 WPM lasts
  a median 3:02). That is deliberate: the early waves are the tutorial.
- `balance_targets_hold` in `typeslayer-core/tests/full_run.rs` pins the broad
  shape of this table so later tuning cannot silently break it.

## Online leaderboard

Agreed with the author in conversation on 2026-11-29; built on the
`leaderboard` branch.

- **What it is.** A public, free-for-all leaderboard. The game will be
  distributed closed-source on itch.io; the repository is private.
- **Host: Firebase** (Firestore plus Cloud Functions), chosen over a Hetzner VM
  because it costs nothing at this scale and there is no server to maintain.
- **Daily run.** Everyone plays the same seed each day, so scores compare. The
  server hands out the seed, so tomorrow's run cannot be practised today.
  Normal play with random seeds stays local and unranked.
- **Scores are computed by the server, never reported by the game.** The game
  submits a replay (seed plus each keystroke and its tick); the server re-runs
  it with its own copy of `typeslayer-core` and stores what it gets. Chosen
  over trusting the client because a download on itch.io cannot be recalled:
  switching to replays after the board is polluted would cut off every copy
  already out there. Server-run live games were ruled out (constant
  connection, lag, always-on server).
- **Fixed tick.** To make replays exact the core now advances only in ticks of
  1/60 s. `update(dt)` banks real time and runs whole ticks; `tick()` runs
  one. Balance figures are unchanged (the simulation already stepped at 60 Hz).
- **Only effective inputs are recorded.** A letter with no enemy out, a symbol,
  Backspace on an empty buffer: none reach the replay. That keeps replays
  small and gives each run exactly one valid record, which `verify` exploits:
  after re-running, the record the game produces must equal the one submitted.
- **`RULES_VERSION`** must be bumped whenever balance, words or logic change in
  a way that alters how a replay plays out. The server accepts only its own
  version, so old copies of the game are told to update.
- **Bots cannot be prevented, only bounded.** A replay proves a score follows
  from the rules, not that a person typed it. `verify` rejects an average
  above 300 WPM or 30 correct keys inside one second. Best effort, and said so.
- **Unique names without accounts.** A name is reserved on first use (case-
  insensitive) and tied to a secret key saved on the player's machine. A
  recovery code, shown at registration and renewable from any signed-in
  machine, moves the name to another computer. No email, no password. Losing
  both key and code loses the name; the owner can free it by hand.
- **Several players per machine** through a "Switch player" entry.
- **Attempts.** Unlimited per day; the best one counts. A one-attempt rule
  could be dodged with a second name. This was my call, stated to the author.
- **Boards.** One per day, plus an all-time board of best daily scores.

## Gameplay v2: endless run (2026-11-29)

Asked for by the author, with three details settled by asking them. This
**replaces** the "Run shape", "Boss" and "Healing" entries under Game rules and
the whole Balance section above; those describe the first version.

- **No rounds.** Waves, intermissions and wave-clear rewards are gone.
  Difficulty is a function of time survived (`typeslayer-core/src/ramp.rs`):
  spawn rate and speed rise, Grunt words lengthen, special kinds unlock and
  then crowd out the Grunt.
- **Endless, with recurring bosses** (author's choice). There is no win state:
  `Phase` is `Playing` or `Lost`. A boss arrives after every 150 s of normal
  play; the countdown stops while one is out. Each is tougher than the last.
- **A boss that arrives takes half of maximum HP and leaves** instead of
  ending the run. Instant death made sense for a single final boss; for a
  recurring one it would turn every run into "die at the first boss you
  cannot beat". My call.
- **Levels are time survived** (author's choice): one every 30 s. Each raises
  maximum HP by 10 and heals 10 (author's choice), so a clean early game banks
  health for later.
- **Medics.** A pickup, modelled as an enemy kind so it shares all the typing
  machinery. Carries a word from a new `[medical]` list, heals 15 HP when
  typed, does no damage and does not break the combo if missed. Arrives every
  16 to 26 s regardless of bosses. Does not count as a kill but does extend
  the combo. My calls throughout; the author asked only for "medical words
  that recover hp".
- **Medical words left the enemy tiers.** "doctor", "nurse", "medicine" and so
  on used to be ordinary enemy words; they now appear only on Medics, so green
  always means healing.
- **`[medical]` is optional in a custom word list.** Without it the built-in
  medical words are used (minus any the list already uses for enemies), so
  word lists written for the first version still load.
- **The Splitter's marker changed from `+` to `%`** so that `+` can mean
  Medic.
- **High-score file.** The columns are now score, level, wpm, accuracy,
  seconds, seed. Lines in the old format (with `won`/`lost`) are still read.
- **`RULES_VERSION` is now 2.**

### Balance

Measured with `typeslayer --simulate --runs 300 --accuracy 95` (seeds 1..301).
The bot always goes for whatever will arrive soonest and needs 0.25 s to find a
new target, so a person at the same speed will do somewhat worse.

| Bot WPM | Lasts 3 min | Lasts 5 min | Median run | Median level | Bosses killed |
|--------:|------------:|------------:|-----------:|-------------:|--------------:|
|      30 |          3% |          0% |       2:18 |            5 |             0 |
|      40 |         98% |          0% |       3:36 |            8 |             0 |
|      50 |        100% |          0% |       4:11 |            9 |             1 |
|      60 |        100% |          4% |       4:33 |           10 |             1 |
|      70 |        100% |         64% |       5:09 |           11 |             1 |
|      80 |        100% |         98% |       6:43 |           14 |             2 |
|     100 |        100% |        100% |       7:51 |           16 |             2 |
|     130 |        100% |        100% |      10:10 |           21 |             3 |
|     280 |        100% |        100% |      16:51 |           34 |             6 |

- **Target kept from the brief:** a 60 WPM, 95% player usually lasts three to
  five minutes. All 300 such runs lasted between 3:48 and 5:26.
- **The ramp has a knee.** It is steep for the first 2.5 minutes so the game
  gets interesting quickly, then gentler, so that typing skill rather than the
  clock decides how much longer a run goes. Before this change 50, 60 and 70
  WPM all died within 25 seconds of each other.
- **Every run ends.** A small quadratic term in the spawn rate guarantees it:
  even a 280 WPM bot (rejected by the leaderboard as inhuman) is dead by 18
  minutes, inside the 30-minute cap on replays.
- **Known weakness.** Runs between 40 and 60 WPM are still closer together
  (3:36 to 4:33) than above 60. Score separates them better than time does.
- `balance_targets_hold` in `typeslayer-core/tests/full_run.rs` pins the shape.

### Leaderboard: how it was built

- **New dependencies**, each for one job: `ureq` (HTTPS client, rustls,
  blocking), `serde` and `serde_json` (the server speaks JSON) in the
  frontend. The core gained none. The server uses `firebase-functions`,
  `firebase-admin` and, for development, `firebase-tools` and `typescript`.
  The Rust `wasm32-unknown-unknown` target was added to the toolchain with the
  author's permission.
- **The verifier is the core, not a port.** `typeslayer-wasm` compiles
  `typeslayer-core` to WebAssembly with a three-function C interface and no
  imports. The server cannot drift from the game because it is the game.
- **The compiled `verifier.wasm` is committed**, so deploying does not need a
  Rust toolchain. `server/build-wasm.sh` rebuilds it; a server test fails if it
  was built from a different rules version than the source.
- **The server code is framework-free below `index.ts`.** `service.ts` knows
  nothing of HTTP or Firestore, so it is tested with an in-memory store, and
  `dev-server.ts` runs the identical handlers locally. One storage contract
  test runs against both the in-memory store and the Firestore emulator.
- **Recovery codes and keys are stored only as SHA-256 hashes.** Both are long
  random values, so a plain hash is enough; a database leak reveals neither.
- **Recovery failures all look the same** (wrong code, unknown name), so the
  endpoint cannot be used to find out which names exist.
- **Up to 10 computers per name.** Signing in on an eleventh signs out the
  oldest.
- **Limits per day:** 5 new names and 10 recovery attempts per address, 300
  submissions per player. Addresses are stored only as keyed hashes.
- **Yesterday's run is accepted until the end of today (UTC)**, so a run that
  crosses midnight still counts for the day it was started.
- **Requests run on background threads**, one per request, replies collected
  each frame. A slow network never freezes the screen. In tests the same code
  runs requests inline so replies are deterministic.
- **The leaderboard address is compiled in** from `frontend/api-url.txt`, empty
  until a server exists. `TYPESLAYER_API` overrides it at run time, which is
  how a development build reaches a local server.
- **Enter on the end screen repeats the same kind of run:** daily after a
  daily, local after a local.
- **A failed submission is retried three times, then dropped.** It is not
  saved to disk for a later launch. Known gap.
- **No replay-generating tool ships in the game.** `bot_replay` is a cargo
  example in `typeslayer-wasm`, used only by the server tests; a shipped one
  would be a ready-made cheat.
- **Not built:** prebuilt downloads per operating system for itch.io.

## Leaderboard v2: GitHub instead of a server (2026-12-01)

The author decided against a paid plan and to open-source the project, with
this repository as the one trusted source. This **replaces** "Online
leaderboard" and "Leaderboard: how it was built" above. The Firebase server,
the WebAssembly verifier and the name, recovery-code and player screens were
built, tested and then removed; they are in the history at commit `46caede`.

- **The repository is the leaderboard.** A run is submitted as an issue whose
  body carries the replay. `.github/workflows/leaderboard.yml` builds
  `typeslayer-board`, replays the run and commits the result to
  `leaderboard/days/<date>.json` and `leaderboard/alltime.json`. The game reads
  those files over HTTPS. No server, no database, no secret, no cost: standard
  runners are free for public repositories (GitHub billing docs, checked
  2026-12-01).
- **Identity is the GitHub login that opened the issue.** GitHub vouches for
  it, so names are unique and cannot be forged, and there is nothing to
  register, recover or store. The price is that submitting needs a GitHub
  account. Fine for the intended audience (Claude Code users).
- **The game talks to GitHub through `gh`**, not with a token of its own. It
  never sees or stores a credential. Reading the boards needs no `gh`.
- **Each player gets their own seed each day** (`ranked_seed(date, login)`).
  Issues are public, so with one shared seed anyone could copy the top
  player's replay into their own issue. Tying the seed to the login makes a
  copied replay fail: it is not a run of the copier's seed. Everyone still
  faces the same difficulty ramp; only words and lanes differ. This replaces
  "everyone plays the same run" from the first design.
- **Seeds are public and derived, not secret.** Anyone can work out
  tomorrow's seed and practise it. With unlimited attempts per day that buys
  only extra practice, and it removes the need for a secret and a scheduled
  job that publishes the seed (which GitHub disables on quiet repositories).
- **Open source does not weaken any of this.** A score counts because the run
  replays, not because anything is hidden.
- **Bots are bounded, not prevented.** The bot used for balancing is in this
  repository, so producing a valid machine-typed run is easy. Runs above 300
  WPM, or with 30 correct keys inside a second, are rejected. Beyond that the
  board is an honour system, and the maintainer can delete entries.
- **The workflow treats the issue as hostile input.** The body reaches the
  checker only through an environment variable and a file, never inside a
  command line. The checker is always built from the default branch.
- **Simultaneous submissions** are handled by retrying: if the push loses a
  race, the job resets to the new board and redoes its update. A concurrency
  group was not used because GitHub cancels all but the newest waiting run,
  which would drop submissions.
- **A damaged board file stops recording** rather than being overwritten.
- **The default leaderboard is this repository** (`frontend/leaderboard-repo.txt`).
  A fork that wants its own board changes that file or sets
  `TYPESLAYER_LEADERBOARD`. An empty or malformed value turns the leaderboard
  off.
- **While the repository is private**, the public file address returns 404, so
  the game falls back to asking `gh` for the file. That lets the owner test
  before going public.
- **The end screen says "submitted", not a rank.** Checking happens on GitHub
  a minute or two later; the leaderboard screen shows the result.
- **Dependencies:** the frontend dropped `serde` and `serde_json` as direct
  dependencies and uses `ureq` only to download board files.
  `typeslayer-board` uses `serde` and `serde_json` for the board files.
- **Planned, not built:** release builds per operating system, and the Claude
  Code plugin (`/typeslayer` asks, downloads the build, verifies its checksum
  and opens it in a new terminal window).

## Leaderboard removed (2026-12-02)

The author asked for the leaderboard to be taken down for now. Everything
under "Online leaderboard", "Leaderboard: how it was built" and "Leaderboard
v2" above is **history, not a description of the code**.

- **Removed:** the `typeslayer-board` crate, the GitHub workflow, the
  `leaderboard/` data folder, the game's online module (GitHub sign-in,
  submission, board download), the Daily run and Leaderboard menu entries and
  screens, the `--offline` flag, and the `ureq` dependency.
- **Also removed from the core:** replay recording and verification
  (`replay.rs`, `RULES_VERSION`) and the daily seed (`daily.rs`). They existed
  only for the leaderboard; leaving them would have been unexplained dead code.
- **Kept:** the fixed 60-per-second tick (`Game::tick`, with `update(dt)`
  banking real time). It is how the game runs now and what the balance was
  tuned on, and it keeps a run exactly reproducible from its seed and inputs,
  which is what a leaderboard would need again.
- **Kept:** the title-screen menu (Play, Quit).
- **To bring it back:** the GitHub version is at commit `bdf3bff`, the
  Firebase version at `46caede`.
- The game has no network code and no dependencies beyond `ratatui`
  (with crossterm) and `rand`.
