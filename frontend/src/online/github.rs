//! The real [`Backend`]: a GitHub repository.
//!
//! Reading the boards is a plain HTTPS download and needs nothing from the
//! player. Signing in and submitting go through `gh`, the GitHub command-line
//! tool, so the game never sees or stores a password or token: it asks `gh`,
//! which the player has already signed in to.

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::Duration;

use typeslayer_board::{ALL_TIME_FILE, BoardFile, Submission, day_file};
use typeslayer_core::Date;
use ureq::Agent;

use super::{ApiError, Backend, Board, Receipt};

/// A download that takes longer than this is treated as offline.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Board files are small; anything larger is not one.
const MAX_BOARD_BYTES: u64 = 2 * 1024 * 1024;

pub struct GitHub {
    /// `owner/name`.
    repo: String,
    agent: Agent,
    /// The `gh` program. Replaced by a script in tests.
    gh: String,
    /// Where raw files are served from. Replaced in tests.
    raw_base: String,
}

/// Whether `text` is an `owner/name` repository reference.
fn is_repo_slug(text: &str) -> bool {
    let part_ok = |part: &str| {
        !part.is_empty()
            && part.len() <= 100
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            && part != "."
            && part != ".."
    };
    match text.split_once('/') {
        Some((owner, name)) => part_ok(owner) && part_ok(name),
        None => false,
    }
}

impl GitHub {
    /// `repo` is `owner/name`. Returns `None` for anything else, which is how
    /// an empty or mistyped setting turns the leaderboard off.
    pub fn new(repo: &str) -> Option<Self> {
        let repo = repo.trim();
        if !is_repo_slug(repo) {
            return None;
        }
        let agent: Agent = Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            // Read "not found" as a status instead of a bare error.
            .http_status_as_error(false)
            .user_agent(concat!("typeslayer/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Some(Self {
            repo: repo.to_string(),
            agent,
            gh: "gh".to_string(),
            raw_base: "https://raw.githubusercontent.com".to_string(),
        })
    }

    pub fn repo(&self) -> &str {
        &self.repo
    }

    /// Runs `gh` and returns what it printed.
    fn gh(&self, args: &[&str], input: Option<&str>) -> Result<String, ApiError> {
        let mut child = Command::new(&self.gh)
            .args(args)
            // Never let gh stop to ask a question or draw on our screen.
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => ApiError::NoGh,
                _ => ApiError::Refused(format!("could not run gh: {error}")),
            })?;
        if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
            // If gh exits early the write fails; its exit status says why.
            let _ = stdin.write_all(text.as_bytes());
        }
        let output = child
            .wait_with_output()
            .map_err(|error| ApiError::Refused(format!("gh did not finish: {error}")))?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).trim().to_string());
        }
        Err(classify_gh_failure(&String::from_utf8_lossy(
            &output.stderr,
        )))
    }

    fn fetch(&self, path: &str) -> Result<Option<String>, ApiError> {
        // HEAD is whatever the repository's default branch is.
        let url = format!("{}/{}/HEAD/leaderboard/{path}", self.raw_base, self.repo);
        let mut response = self
            .agent
            .get(&url)
            .call()
            .map_err(|error| ApiError::Offline(error.to_string()))?;
        match response.status().as_u16() {
            200 => response
                .body_mut()
                .with_config()
                .limit(MAX_BOARD_BYTES)
                .read_to_string()
                .map(Some)
                .map_err(|error| ApiError::Offline(error.to_string())),
            404 => Ok(None),
            status if status >= 500 => Err(ApiError::Offline(format!("server error {status}"))),
            status => Err(ApiError::Protocol(format!("unexpected status {status}"))),
        }
    }
}

/// Turns what `gh` printed on failure into something the game can act on.
fn classify_gh_failure(stderr: &str) -> ApiError {
    let lower = stderr.to_lowercase();
    let mentions = |needles: &[&str]| needles.iter().any(|needle| lower.contains(needle));
    if mentions(&[
        "gh auth login",
        "not logged in",
        "authentication",
        "http 401",
    ]) {
        ApiError::NotSignedIn
    } else if mentions(&[
        "could not resolve",
        "dial tcp",
        "timeout",
        "timed out",
        "connection refused",
        "network is unreachable",
        "no such host",
    ]) {
        ApiError::Offline(stderr.trim().to_string())
    } else {
        let first = stderr.lines().find(|line| !line.trim().is_empty());
        ApiError::Refused(match first {
            Some(line) => format!("GitHub said: {}", line.trim()),
            None => "GitHub refused the request".to_string(),
        })
    }
}

impl Backend for GitHub {
    fn whoami(&self) -> Result<String, ApiError> {
        let login = self.gh(&["api", "user", "--jq", ".login"], None)?;
        let plausible = !login.is_empty()
            && login.len() <= 39
            && login
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-');
        if plausible {
            Ok(login)
        } else {
            Err(ApiError::Protocol(format!("odd login {login:?}")))
        }
    }

    fn submit(&self, date: Date, replay: &str) -> Result<Receipt, ApiError> {
        let submission = Submission {
            date,
            replay: replay.to_string(),
        };
        let title = Submission::title(date);
        let printed = self.gh(
            &[
                "issue",
                "create",
                "--repo",
                &self.repo,
                "--title",
                &title,
                "--body-file",
                "-",
            ],
            Some(&submission.body()),
        )?;
        // gh prints the new issue's address, last.
        match printed
            .lines()
            .rev()
            .find(|line| line.starts_with("https://"))
        {
            Some(url) => Ok(Receipt {
                url: url.trim().to_string(),
            }),
            None => Err(ApiError::Protocol("gh did not report an issue".into())),
        }
    }

    fn board(&self, board: Board, date: Date) -> Result<BoardFile, ApiError> {
        let path = match board {
            Board::Daily => day_file(date).to_string_lossy().replace('\\', "/"),
            Board::AllTime => ALL_TIME_FILE.to_string(),
        };
        let text = match self.fetch(&path)? {
            Some(text) => Some(text),
            // Not there. Either nobody has played yet, or the repository is
            // private and only a signed-in gh can see it; try that quietly.
            None => self
                .gh(
                    &[
                        "api",
                        &format!("repos/{}/contents/leaderboard/{path}", self.repo),
                        "-H",
                        "Accept: application/vnd.github.raw+json",
                    ],
                    None,
                )
                .ok(),
        };
        match text {
            Some(text) => BoardFile::parse(&text).map_err(ApiError::Protocol),
            None => Ok(BoardFile::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: Date = Date {
        year: 2026,
        month: 12,
        day: 1,
    };

    #[test]
    fn only_owner_slash_name_is_a_repository() {
        for good in ["vladcipariu91/typeslayer", " a/b ", "My-Org/repo.name_2"] {
            assert!(GitHub::new(good).is_some(), "{good:?}");
        }
        for bad in [
            "",
            "typeslayer",
            "a/b/c",
            "/b",
            "a/",
            "a b/c",
            "https://github.com/a/b",
            "../x",
            "a/..",
            "a/b?x=1",
        ] {
            assert!(GitHub::new(bad).is_none(), "{bad:?}");
        }
        assert_eq!(GitHub::new(" a/b\n").expect("valid").repo(), "a/b");
    }

    #[test]
    fn gh_failures_are_sorted_into_what_the_player_can_do() {
        assert_eq!(
            classify_gh_failure("To get started with GitHub CLI, please run:  gh auth login\n"),
            ApiError::NotSignedIn
        );
        assert_eq!(
            classify_gh_failure("gh: Requires authentication (HTTP 401)"),
            ApiError::NotSignedIn
        );
        assert!(matches!(
            classify_gh_failure("error connecting to api.github.com: dial tcp: lookup failed"),
            ApiError::Offline(_)
        ));
        assert_eq!(
            classify_gh_failure("\nGraphQL: Issues are disabled for this repo\nmore"),
            ApiError::Refused("GitHub said: GraphQL: Issues are disabled for this repo".into())
        );
        assert_eq!(
            classify_gh_failure(""),
            ApiError::Refused("GitHub refused the request".into())
        );
    }

    #[test]
    fn a_missing_gh_is_reported_as_such() {
        let mut github = GitHub::new("a/b").expect("valid");
        github.gh = "definitely-not-a-real-program-xyz".into();
        assert_eq!(github.whoami(), Err(ApiError::NoGh));
        assert_eq!(github.submit(DAY, "TSR1:2:1:1:"), Err(ApiError::NoGh));
    }

    #[test]
    fn an_unreachable_host_is_offline_not_a_panic() {
        let mut github = GitHub::new("a/b").expect("valid");
        // Port 9 (discard) on localhost: nothing listens there.
        github.raw_base = "http://127.0.0.1:9".into();
        assert!(matches!(
            github.board(Board::Daily, DAY),
            Err(ApiError::Offline(_))
        ));
    }

    /// Stands a shell script in for `gh` and checks exactly what the game
    /// asks it to do.
    #[cfg(unix)]
    mod with_a_fake_gh {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        use std::path::PathBuf;

        use super::*;

        fn fake_gh(name: &str, script: &str) -> (GitHub, PathBuf) {
            let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../target/tmp-fake-gh")
                .join(name);
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).expect("scratch dir");
            let program = dir.join("gh");
            fs::write(
                &program,
                format!("#!/bin/sh\ncd \"{}\"\n{script}\n", dir.display()),
            )
            .expect("write script");
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).expect("chmod");
            let mut github = GitHub::new("octo-org/typeslayer").expect("valid");
            github.gh = program.to_string_lossy().into_owned();
            // Nothing listens here, so board() falls through to gh at once.
            github.raw_base = "http://127.0.0.1:9".into();
            (github, dir)
        }

        #[test]
        fn whoami_asks_gh_for_the_login() {
            let (github, dir) = fake_gh("whoami", "echo \"$@\" > args; echo octocat");
            assert_eq!(github.whoami(), Ok("octocat".to_string()));
            assert_eq!(
                fs::read_to_string(dir.join("args")).expect("args").trim(),
                "api user --jq .login"
            );
        }

        #[test]
        fn a_strange_login_is_not_trusted() {
            let (github, _) = fake_gh("oddlogin", "echo 'not a login!'");
            assert!(matches!(github.whoami(), Err(ApiError::Protocol(_))));
        }

        #[test]
        fn not_being_signed_in_is_recognised() {
            let (github, _) = fake_gh(
                "signedout",
                "echo 'To get started with GitHub CLI, please run:  gh auth login' >&2; exit 4",
            );
            assert_eq!(github.whoami(), Err(ApiError::NotSignedIn));
        }

        #[test]
        fn submitting_opens_an_issue_with_the_replay_in_its_body() {
            let (github, dir) = fake_gh(
                "submit",
                "echo \"$@\" > args; cat > body; echo 'Creating issue in octo-org/typeslayer'; echo https://github.com/octo-org/typeslayer/issues/42",
            );
            let receipt = github.submit(DAY, "TSR1:2:99:600:5a").expect("submitted");
            assert_eq!(
                receipt.url,
                "https://github.com/octo-org/typeslayer/issues/42"
            );
            assert_eq!(
                fs::read_to_string(dir.join("args")).expect("args").trim(),
                "issue create --repo octo-org/typeslayer --title score: 2026-12-01 --body-file -"
            );
            let body = fs::read_to_string(dir.join("body")).expect("body");
            let parsed = Submission::parse(&body).expect("a valid submission");
            assert_eq!(parsed.date, DAY);
            assert_eq!(parsed.replay, "TSR1:2:99:600:5a");
        }

        #[test]
        fn a_refused_issue_is_reported_in_githubs_words() {
            let (github, _) = fake_gh(
                "refused",
                "cat > /dev/null; echo 'GraphQL: Issues are disabled' >&2; exit 1",
            );
            assert_eq!(
                github.submit(DAY, "x"),
                Err(ApiError::Refused(
                    "GitHub said: GraphQL: Issues are disabled".into()
                ))
            );
        }
    }
}
