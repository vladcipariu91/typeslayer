# Typeslayer

A terminal typing roguelike. Words march down the screen at you; type a word to
kill the enemy carrying it. There are no rounds and no finish line: the game
gets harder the longer you last, a boss turns up every few minutes, and you
have one life. A typical run is three to five minutes; a fast typist can go
past ten.

```
┌ TYPESLAYER ──────────────────────────────────────────────────────────────────┐
│ HP ████████████████████ 100/100    Level 1    0:11                           │
│ Score 0    Combo 0 (x1.00)    2 WPM    100% acc                              │
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│                                              wed                             │
│                            bend                                              │
│        mad                                                                   │
│                                                      grip                    │
│             leap                                                             │
│                                                                              │
│════════════════════════════════════ /^\ ═════════════════════════════════════│
└──────────────────────────────────────────────────────────────────────────────┘
┌──────────────────────────────────────────────────────────────────────────────┐
│ > le_                                                              Tab pause │
└──────────────────────────────────────────────────────────────────────────────┘
```

## Run

You need Rust 1.88 or newer (required by ratatui 0.30 and rand 0.10) and a terminal
of at least 60 columns by 20 rows. Submitting to the leaderboard also needs
the GitHub command-line tool, `gh`; playing does not.

```bash
cargo run --release -p frontend
```

Options go after `--`:

```bash
cargo run --release -p frontend -- --seed 42
```

| Option | What it does |
|---|---|
| `--seed <N>` | Play a specific run. The same seed gives the same enemies and words. The seed of every run is shown on its end screen. |
| `--words <FILE>` | Use your own word list instead of the built-in one (format below). |
| `--scores <FILE>` | Keep high scores in this file. |
| `--no-scores` | Do not read or write a high-score file. |
| `--offline` | Do not contact the leaderboard (GitHub). |
| `--simulate` | Play bot runs without a screen and print how long they last. Takes `--wpm`, `--accuracy` and `--runs`. |
| `-h`, `--help` | Show help. |
| `-V`, `--version` | Show the version. |

## Controls

| Where | Key | Action |
|---|---|---|
| Menus | `Up` / `Down` | Move |
| Menus | `Enter` | Select |
| Title | `Esc` | Quit |
| Playing | `a`-`z` | Type |
| Playing | `Backspace` | Delete the last letter |
| Playing | `Ctrl+U` | Clear everything typed |
| Playing | `Tab` or `Esc` | Pause |
| Paused | `Enter` or `Tab` | Resume |
| Paused | `Esc` | Quit |
| End screen | `Enter` | Play again |
| End screen | `Tab` | Back to the title |
| End screen | `Esc` | Quit |
| Leaderboard | `Left` / `Right` | Switch between today and all time |
| Other screens | `Esc` | Back |
| Anywhere | `Ctrl+C` | Quit immediately |

`Esc` never ends a run on the first press: from the middle of a game it takes
two (pause, then quit).

## How it plays

- Every enemy carries a word. Type it and the enemy dies; let it reach the
  line at the bottom and you take damage. At 0 HP the run is over. There is no
  way to win, only to last longer and score more.
- As you type, the words that match so far are highlighted. A letter that
  matches nothing is rejected: it costs accuracy and breaks your combo, but
  you do not have to delete it. Use `Backspace` to switch to another word.
- Each word in a row raises the score multiplier, up to x3 at 40. A wrong key
  or taking a hit resets it.
- **Levels.** Every 30 seconds survived is a new level. Each one raises your
  maximum HP by 10 and heals you by 10. Enemies come faster and quicker, their
  words get longer, and new kinds appear.
- **Medics.** Every 16 to 26 seconds a green `+` word drifts down: a medical
  word such as `bandage` or `suture`. Type it to restore 15 HP. If you miss it,
  it leaves without hurting you.
- **Bosses.** After every two and a half minutes of normal play a boss
  arrives. Ordinary enemies stop while it is out; it summons its own. Each boss
  needs more words than the last. If it reaches you it takes half your maximum
  HP and leaves.
- Words are hidden while the game is paused.

| Thing | Marker | Behaviour |
|---|---|---|
| Grunt | (none) | Steady pace. Its words get longer as the run goes on. |
| Runner | `>` | Short word, fast, light hit. |
| Brute | `#` | Long word, slow, heavy hit. |
| Lurker | `~` | Creeps, then lunges. |
| Splitter | `%` | Splits into two Shards when killed. |
| Shard | `.` | Fast fragment of a Splitter. |
| Boss | box | Many words, summons minions, takes half your max HP if it arrives. |
| Medic | `+` (green) | Not an enemy. Its word heals you. |

Enemies about to arrive turn red.

## Custom word lists

```
# comments start with a hash
[easy]
cat dog sun
[medium]
planet garden
[hard]
labyrinth
[medical]
herb potion
```

Words are separated by spaces or newlines. Only the letters a-z are allowed
(upper case is folded), 2 to 24 letters each. The three enemy tiers must be
present and no word may appear twice. `[medical]` is optional: leave it out
and the built-in medical words are used. A problem is reported with its line number and
the game does not start:

```
typeslayer: words.txt: line 7: duplicate word "cat" (first seen on line 3)
```

The built-in list has 1,800 enemy words and 67 medical words in
`typeslayer-core/data/words.txt`.

## High scores

The ten best runs are kept in a plain text file:

| System | Location |
|---|---|
| macOS | `~/Library/Application Support/typeslayer/scores.txt` |
| Linux | `$XDG_DATA_HOME/typeslayer/scores.txt`, or `~/.local/share/typeslayer/scores.txt` |
| Windows | `%APPDATA%\typeslayer\scores.txt` |

Set `TYPESLAYER_SCORES` or pass `--scores <FILE>` to put it somewhere else. If
the file cannot be written the game says so on the end screen and carries on.

## Online leaderboard

The leaderboard lives in this GitHub repository. There is no server.

- **Daily run.** "Daily run (ranked)" on the title screen plays today's ranked
  run (the day is UTC). Your best score of the day counts; try as often as you
  like. "Play" stays a local, unranked run.
- **Your name is your GitHub login.** Nothing to register. The first daily run
  of a session asks the GitHub command-line tool who is signed in.
- **What you need to submit:** a GitHub account and [`gh`](https://cli.github.com)
  installed and signed in (`gh auth login`). Viewing the leaderboard needs
  neither.
- **How a score gets there.** The game does not send its score. It opens an
  issue on this repository containing a recording of the run. A GitHub Action
  replays it with the real game rules and, if it holds up, writes the score
  into `leaderboard/`. It appears on the board a minute or two later.
- **Everyone gets their own run each day**, derived from the date and their
  login. The difficulty is identical; the words differ. This is what stops one
  player handing in another's recording.
- **Bots.** A replay proves a score follows from the rules, not that a person
  typed it. Runs faster than 300 WPM are rejected; beyond that this is an
  honour system.

`--offline` turns all of this off. Daily runs always use the built-in word
list, whatever `--words` says.

### Running your own leaderboard

A fork has everything it needs: the workflow in
`.github/workflows/leaderboard.yml` and the checker in `typeslayer-board/`.

1. Fork the repository (it must be public for other people to submit) and make
   sure Issues and Actions are enabled on the fork.
2. Put the fork's `owner/name` in `frontend/leaderboard-repo.txt` and build,
   or set `TYPESLAYER_LEADERBOARD=owner/name` when running.
3. If the default branch is protected, let GitHub Actions push to it: the
   workflow commits each accepted run.

When the game rules change, bump `RULES_VERSION` in
`typeslayer-core/src/balance.rs`. The checker then turns away runs from older
builds with "please update".

## Building release binaries

```bash
cargo build --release -p frontend
```

The binary is `target/release/typeslayer` (`typeslayer.exe` on Windows). It is
self-contained: the word list is compiled in, so the one file is all you need
to copy.

To build for another platform, add its target and pass `--target`:

```bash
rustup target add x86_64-unknown-linux-musl
```

```bash
cargo build --release -p frontend --target x86_64-unknown-linux-musl
```

The result lands in `target/<target>/release/`. Cross-compiling may also need
a linker for that target; building on the platform itself avoids that.

## Project layout

| Path | What it is |
|---|---|
| `typeslayer-core/` | The game itself. No I/O of any kind: no files, terminal or clock. Time comes in as `Game::update(dt)` and randomness from the seed given to `Game::new`, so the same crate can sit behind any frontend. |
| `typeslayer-core/src/balance.rs` | Every tuning number. |
| `frontend/` | The terminal frontend (ratatui + crossterm): input, drawing, the high-score file, the leaderboard client. Builds the `typeslayer` binary. |
| `typeslayer-board/` | The leaderboard's file format and the checker the GitHub Action runs on each submitted run. |
| `.github/workflows/leaderboard.yml` | The Action: replays a submitted run and commits the score. |
| `leaderboard/` | The boards themselves, as JSON written by that Action. |
| `DECISIONS.md` | Design calls and the balance table. |
| `PROGRESS.md` | What is done and what is not. |

## Development

```bash
cargo fmt --all
```

```bash
cargo clippy --workspace --all-targets -- -D warnings
```

```bash
cargo test --workspace
```

To see how a change affects difficulty, run the bot:

```bash
cargo run --release -p frontend -- --simulate --wpm 60 --accuracy 95 --runs 500
```

To look at every screen without playing:

```bash
cargo test -p frontend gallery -- --ignored --nocapture
```
