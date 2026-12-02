//! Talking to the leaderboard.
//!
//! The leaderboard is a GitHub repository: a run is submitted by opening an
//! issue that carries its replay, and the boards are JSON files a workflow
//! writes back into the repository. This module describes that conversation
//! ([`Backend`]) and runs it off the main thread ([`Online`]) so a slow
//! network cannot freeze the screen. [`github::GitHub`] is the real thing.

pub mod github;

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

pub use typeslayer_board::{BoardFile, Entry};
use typeslayer_core::Date;

/// Which leaderboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Board {
    /// Today's runs.
    Daily,
    /// Every player's best run ever.
    AllTime,
}

/// Proof that a run was handed in: the issue it became.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Receipt {
    pub url: String,
}

/// Why a request failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// GitHub could not be reached.
    Offline(String),
    /// The GitHub command-line tool is not installed.
    NoGh,
    /// It is installed but nobody is signed in.
    NotSignedIn,
    /// GitHub answered with a refusal. The text is for the player.
    Refused(String),
    /// GitHub answered with something this game does not understand.
    Protocol(String),
}

impl ApiError {
    /// Whether trying again shortly might work.
    pub fn is_temporary(&self) -> bool {
        matches!(self, ApiError::Offline(_))
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Offline(_) => write!(f, "could not reach GitHub"),
            ApiError::NoGh => write!(
                f,
                "ranked runs need the GitHub command-line tool: install gh from cli.github.com"
            ),
            ApiError::NotSignedIn => write!(
                f,
                "sign in to GitHub first: run `gh auth login` in a terminal"
            ),
            ApiError::Refused(message) => write!(f, "{message}"),
            ApiError::Protocol(_) => write!(f, "GitHub gave an answer this game cannot read"),
        }
    }
}

impl std::error::Error for ApiError {}

/// The leaderboard, as the game sees it. Calls block; use [`Online`] to make
/// them from the interface.
pub trait Backend: Send + Sync + 'static {
    /// The GitHub login of whoever is signed in on this machine.
    fn whoami(&self) -> Result<String, ApiError>;
    /// Hands in a finished run for checking.
    fn submit(&self, date: Date, replay: &str) -> Result<Receipt, ApiError>;
    /// A board's entries, best first. `date` picks the day for the daily one.
    fn board(&self, board: Board, date: Date) -> Result<BoardFile, ApiError>;
}

/// The answer to a request made through [`Online`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    WhoAmI(Result<String, ApiError>),
    Submitted(Result<Receipt, ApiError>),
    Board(Board, Result<BoardFile, ApiError>),
}

/// Runs [`Backend`] calls in the background and hands back their replies.
pub struct Online {
    backend: Arc<dyn Backend>,
    sender: Sender<Reply>,
    receiver: Receiver<Reply>,
    /// Run requests on the calling thread instead. For tests, where a reply
    /// must be there by the next line.
    inline: bool,
}

impl Online {
    pub fn new(backend: Arc<dyn Backend>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            backend,
            sender,
            receiver,
            inline: false,
        }
    }

    /// Like [`Online::new`], but every request completes before `request`
    /// returns.
    pub fn inline(backend: Arc<dyn Backend>) -> Self {
        Self {
            inline: true,
            ..Self::new(backend)
        }
    }

    /// Starts a request. Its reply turns up in a later [`Online::poll`].
    pub fn request(&self, job: impl FnOnce(&dyn Backend) -> Reply + Send + 'static) {
        let backend = Arc::clone(&self.backend);
        let sender = self.sender.clone();
        let work = move || {
            // The receiver is gone only if the app is; nothing to do then.
            let _ = sender.send(job(backend.as_ref()));
        };
        if self.inline {
            work();
        } else {
            std::thread::spawn(work);
        }
    }

    /// Every reply that has arrived since the last call.
    pub fn poll(&self) -> Vec<Reply> {
        self.receiver.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixed;

    impl Backend for Fixed {
        fn whoami(&self) -> Result<String, ApiError> {
            Ok("octocat".into())
        }
        fn submit(&self, _: Date, _: &str) -> Result<Receipt, ApiError> {
            Err(ApiError::Offline("no route".into()))
        }
        fn board(&self, _: Board, _: Date) -> Result<BoardFile, ApiError> {
            Ok(BoardFile::default())
        }
    }

    const DAY: Date = Date {
        year: 2026,
        month: 12,
        day: 1,
    };

    #[test]
    fn inline_requests_reply_at_once_and_in_order() {
        let online = Online::inline(Arc::new(Fixed));
        assert!(online.poll().is_empty());
        online.request(|backend| Reply::WhoAmI(backend.whoami()));
        online.request(|backend| Reply::Submitted(backend.submit(DAY, "x")));
        let replies = online.poll();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0], Reply::WhoAmI(Ok("octocat".into())));
        assert!(matches!(&replies[1], Reply::Submitted(Err(error)) if error.is_temporary()));
        assert!(online.poll().is_empty());
    }

    #[test]
    fn background_requests_arrive_eventually() {
        let online = Online::new(Arc::new(Fixed));
        online.request(|backend| Reply::Board(Board::AllTime, backend.board(Board::AllTime, DAY)));
        let mut replies = Vec::new();
        for _ in 0..500 {
            replies.extend(online.poll());
            if !replies.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(
            replies,
            [Reply::Board(Board::AllTime, Ok(BoardFile::default()))]
        );
    }

    #[test]
    fn errors_tell_the_player_what_to_do() {
        assert!(ApiError::NoGh.to_string().contains("cli.github.com"));
        assert!(ApiError::NotSignedIn.to_string().contains("gh auth login"));
        assert_eq!(
            ApiError::Offline("dns: xyz".into()).to_string(),
            "could not reach GitHub"
        );
        assert_eq!(ApiError::Refused("no".into()).to_string(), "no");
        assert!(!ApiError::NoGh.is_temporary());
    }
}
