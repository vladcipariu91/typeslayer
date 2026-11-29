# Typeslayer — Command Cheat Sheet

Run everything from the workspace root (`typeslayer/`).
`-p <name>` picks the crate: `frontend` or `typeslayer-core`.

## Build & run
Book: Ch 1.3 "Hello, Cargo!" — https://doc.rust-lang.org/book/ch01-03-hello-cargo.html

| Command | What it does |
|---|---|
| `cargo check` | Type-check the whole workspace, no binary. Fastest feedback loop. |
| `cargo build` | Compile the whole workspace (debug). |
| `cargo run -p frontend` | Build and run the game. |
| `cargo run -p frontend --release` | Run the optimised build. |
| `cargo clean` | Delete `target/`. Use only when the build is acting strangely. |

## Workspace
Book: Ch 14.3 "Cargo Workspaces" — https://doc.rust-lang.org/book/ch14-03-cargo-workspaces.html

| Command | What it does |
|---|---|
| `cargo build -p typeslayer-core` | Build only the core lib. |
| `cargo add <crate> -p typeslayer-core` | Add a dependency to core (e.g. `rand`). |
| `cargo add <crate> -p frontend` | Add a dependency to frontend (e.g. `ratatui`, M11). |
| `cargo tree` | Show the dependency graph. |
| `cargo update` | Update `Cargo.lock` within allowed versions. |

## Error handling (Milestone 7)
Book: Ch 9.1 "Unrecoverable Errors with panic!" — https://doc.rust-lang.org/book/ch09-01-unrecoverable-errors-with-panic.html

| Command | What it does |
|---|---|
| `RUST_BACKTRACE=1 cargo run -p frontend` | Show a backtrace when it panics. |
| `cargo run -p frontend < /dev/null` | Feed instant EOF to stdin. Tests Task 3 (should exit, not loop). |
| `printf "vlad\n\ncat\n" \| cargo run -p frontend` | Pipe scripted input. Tests Task 4 (the empty line shouldn't count as a miss). |
| `echo $?` | Print the last command's exit code. Tests Task 10 (non-zero on failure). |
| Ctrl-D (while the game runs) | Send EOF by hand. |

## Tests (Milestone 9)
Book: Ch 11.2 "Controlling How Tests Are Run" — https://doc.rust-lang.org/book/ch11-02-running-tests.html

| Command | What it does |
|---|---|
| `cargo test` | Run all tests in the workspace. |
| `cargo test -p typeslayer-core` | Run only core tests. |
| `cargo test <name>` | Run tests whose name contains `<name>`. |
| `cargo test -- --nocapture` | Show `println!` output from tests. |

## Code quality
| Command | What it does |
|---|---|
| `cargo fmt` | Format all code. |
| `cargo clippy --workspace` | Lint. Read every warning, they teach idioms. |

## Docs
Book: Ch 14.2 "Publishing a Crate to Crates.io" (doc comments) — https://doc.rust-lang.org/book/ch14-02-publishing-to-crates-io.html

| Command | What it does |
|---|---|
| `cargo doc --open` | Build and open docs for your crates and their deps (e.g. `rand` API). |
| `rustup doc --book` | Open the Rust Book offline. |
| `rustup doc --std` | Open the std library docs offline (e.g. `str::lines`, `str::parse`). |
