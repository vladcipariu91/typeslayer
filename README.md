# Typeslayer

A terminal typing roguelike. Words march down the screen at you; type a word to
kill the enemy carrying it. Ten waves, a boss at the end, one life. A full run
takes about five minutes.

```
┌ TYPESLAYER ──────────────────────────────────────────────────────────────────┐
│ HP ████████████████████ 100/100    Wave 1/10                                 │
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
of at least 60 columns by 20 rows.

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
| `--simulate` | Play bot runs without a screen and print balance figures. Takes `--wpm`, `--accuracy` and `--runs`. |
| `-h`, `--help` | Show help. |
| `-V`, `--version` | Show the version. |

## Controls

| Where | Key | Action |
|---|---|---|
| Title | `Enter` | Start a run |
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
| Anywhere | `Ctrl+C` | Quit immediately |

`Esc` never ends a run on the first press: from the middle of a game it takes
two (pause, then quit).

## How it plays

- Every enemy carries a word. Type it and the enemy dies; let it reach the
  line at the bottom and you take damage. At 0 HP the run is over.
- As you type, the enemies whose words match so far are highlighted. A letter
  that matches nothing is rejected: it costs accuracy and breaks your combo,
  but you do not have to delete it. Use `Backspace` to switch to another word.
- Each kill in a row raises the score multiplier, up to x3 at 40. A wrong key
  or taking a hit resets it.
- Surviving a wave restores 10 HP and pays a bonus.
- Words are hidden while the game is paused.

| Enemy | Marker | Behaviour |
|---|---|---|
| Grunt | (none) | Steady pace. Its words get longer as the run goes on. |
| Runner | `>` | Short word, fast, light hit. |
| Brute | `#` | Long word, slow, heavy hit. |
| Lurker | `~` | Creeps, then lunges. |
| Splitter | `+` | Splits into two Shards when killed. |
| Shard | `.` | Fast fragment of a Splitter. |
| Boss | box | Twelve words, summons minions, and ends the run if it arrives. |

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
```

Words are separated by spaces or newlines. Only the letters a-z are allowed
(upper case is folded), 2 to 24 letters each. All three tiers must be present
and no word may appear twice. A problem is reported with its line number and
the game does not start:

```
typeslayer: words.txt: line 7: duplicate word "cat" (first seen on line 3)
```

The built-in list has 1,809 words in `typeslayer-core/data/words.txt`.

## High scores

The ten best runs are kept in a plain text file:

| System | Location |
|---|---|
| macOS | `~/Library/Application Support/typeslayer/scores.txt` |
| Linux | `$XDG_DATA_HOME/typeslayer/scores.txt`, or `~/.local/share/typeslayer/scores.txt` |
| Windows | `%APPDATA%\typeslayer\scores.txt` |

Set `TYPESLAYER_SCORES` or pass `--scores <FILE>` to put it somewhere else. If
the file cannot be written the game says so on the end screen and carries on.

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
| `frontend/` | The terminal frontend (ratatui + crossterm): input, drawing, the high-score file. Builds the `typeslayer` binary. |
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
