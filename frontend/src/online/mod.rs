//! Talking to the leaderboard server.
//!
//! The game never trusts itself here: it sends a replay and the server works
//! out the score. This module only describes the conversation ([`Api`]) and
//! runs it off the main thread ([`Online`]) so a slow network cannot freeze
//! the screen. [`http::HttpApi`] is the real implementation.

pub mod http;
pub mod profiles;

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use serde::Deserialize;

/// Today's shared run.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Daily {
    /// `YYYY-MM-DD`, in UTC.
    pub date: String,
    /// The seed as decimal text (a u64 does not survive JSON numbers).
    pub seed: String,
    #[serde(rename = "rulesVersion")]
    pub rules_version: u32,
}

/// A freshly claimed name.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Registered {
    pub name: String,
    /// Proves this computer may post as `name`. Kept on disk, never shown.
    pub key: String,
    /// Shown to the player once, to move the name to another computer.
    #[serde(rename = "recoveryCode")]
    pub recovery_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Recovered {
    pub name: String,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct NewCode {
    pub name: String,
    #[serde(rename = "recoveryCode")]
    pub recovery_code: String,
}

/// The server's verdict on a submitted run.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Submitted {
    pub name: String,
    pub date: String,
    /// What the server computed from the replay.
    pub score: u64,
    pub level: u32,
    pub seconds: u32,
    /// Whether this run beat the player's earlier best for the day.
    pub improved: bool,
    /// The player's best score for the day.
    pub best: u64,
    /// Where that best stands on the day's board, 1 being first.
    pub rank: u32,
    #[serde(rename = "allTimeBest")]
    pub all_time_best: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TopEntry {
    pub rank: u32,
    pub name: String,
    pub score: u64,
    pub level: u32,
    pub seconds: u32,
    pub wpm: u32,
    pub accuracy: u32,
    pub date: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Top {
    pub entries: Vec<TopEntry>,
    /// The asking player's own standing, if they are on the board.
    pub me: Option<TopEntry>,
}

/// Which leaderboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Board {
    /// Today's run.
    Daily,
    /// Every player's best daily score ever.
    AllTime,
}

/// Why a request failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// The server could not be reached at all.
    Offline(String),
    /// The server answered with a refusal. `code` is machine-readable
    /// (`name_taken`, `rate_limited`, ...); `message` is for the player.
    Refused { code: String, message: String },
    /// The server answered with something this game does not understand.
    Protocol(String),
}

impl ApiError {
    /// Whether the server refused with this particular code.
    pub fn is(&self, wanted: &str) -> bool {
        matches!(self, ApiError::Refused { code, .. } if code == wanted)
    }

    /// Whether trying again later might work.
    pub fn is_temporary(&self) -> bool {
        matches!(self, ApiError::Offline(_))
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ApiError::Offline(_) => write!(f, "could not reach the leaderboard"),
            ApiError::Refused { message, .. } => write!(f, "{message}"),
            ApiError::Protocol(_) => {
                write!(f, "the leaderboard gave an answer this game cannot read")
            }
        }
    }
}

impl std::error::Error for ApiError {}

/// The leaderboard server, as the game sees it. Calls block; use [`Online`]
/// to make them from the interface.
pub trait Api: Send + Sync + 'static {
    fn daily(&self) -> Result<Daily, ApiError>;
    fn register(&self, name: &str) -> Result<Registered, ApiError>;
    fn recover(&self, name: &str, recovery_code: &str) -> Result<Recovered, ApiError>;
    fn new_recovery_code(&self, key: &str) -> Result<NewCode, ApiError>;
    fn submit(&self, key: &str, date: &str, replay: &str) -> Result<Submitted, ApiError>;
    fn top(&self, board: Board, name: Option<&str>) -> Result<Top, ApiError>;
}

/// The answer to a request made through [`Online`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Daily(Result<Daily, ApiError>),
    Registered(Result<Registered, ApiError>),
    Recovered(Result<Recovered, ApiError>),
    NewCode(Result<NewCode, ApiError>),
    Submitted(Result<Submitted, ApiError>),
    Top(Board, Result<Top, ApiError>),
}

/// Runs [`Api`] calls in the background and hands back their replies.
pub struct Online {
    api: Arc<dyn Api>,
    sender: Sender<Reply>,
    receiver: Receiver<Reply>,
    /// Run requests on the calling thread instead. For tests, where a reply
    /// must be there by the next line.
    inline: bool,
}

impl Online {
    pub fn new(api: Arc<dyn Api>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            api,
            sender,
            receiver,
            inline: false,
        }
    }

    /// Like [`Online::new`], but every request completes before `request`
    /// returns.
    pub fn inline(api: Arc<dyn Api>) -> Self {
        Self {
            inline: true,
            ..Self::new(api)
        }
    }

    /// Starts a request. Its reply turns up in a later [`Online::poll`].
    pub fn request(&self, job: impl FnOnce(&dyn Api) -> Reply + Send + 'static) {
        let api = Arc::clone(&self.api);
        let sender = self.sender.clone();
        let work = move || {
            // The receiver is gone only if the app is; nothing to do then.
            let _ = sender.send(job(api.as_ref()));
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

    impl Api for Fixed {
        fn daily(&self) -> Result<Daily, ApiError> {
            Ok(Daily {
                date: "2026-11-29".into(),
                seed: "7".into(),
                rules_version: 2,
            })
        }
        fn register(&self, _: &str) -> Result<Registered, ApiError> {
            Err(ApiError::Refused {
                code: "name_taken".into(),
                message: "that name is already taken".into(),
            })
        }
        fn recover(&self, _: &str, _: &str) -> Result<Recovered, ApiError> {
            Err(ApiError::Offline("no route".into()))
        }
        fn new_recovery_code(&self, _: &str) -> Result<NewCode, ApiError> {
            Err(ApiError::Protocol("eh".into()))
        }
        fn submit(&self, _: &str, _: &str, _: &str) -> Result<Submitted, ApiError> {
            Err(ApiError::Offline("no route".into()))
        }
        fn top(&self, _: Board, _: Option<&str>) -> Result<Top, ApiError> {
            Ok(Top {
                entries: Vec::new(),
                me: None,
            })
        }
    }

    #[test]
    fn inline_requests_reply_at_once_and_in_order() {
        let online = Online::inline(Arc::new(Fixed));
        assert!(online.poll().is_empty());
        online.request(|api| Reply::Daily(api.daily()));
        online.request(|api| Reply::Registered(api.register("vlad")));
        let replies = online.poll();
        assert_eq!(replies.len(), 2);
        assert!(matches!(&replies[0], Reply::Daily(Ok(daily)) if daily.seed == "7"));
        assert!(matches!(&replies[1], Reply::Registered(Err(error)) if error.is("name_taken")));
        assert!(online.poll().is_empty());
    }

    #[test]
    fn background_requests_arrive_eventually() {
        let online = Online::new(Arc::new(Fixed));
        online.request(|api| Reply::Top(Board::AllTime, api.top(Board::AllTime, None)));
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
            [Reply::Top(
                Board::AllTime,
                Ok(Top {
                    entries: Vec::new(),
                    me: None
                })
            )]
        );
    }

    #[test]
    fn errors_read_well_and_classify() {
        let offline = ApiError::Offline("dns failure: xyz".into());
        assert!(offline.is_temporary() && !offline.is("name_taken"));
        assert_eq!(offline.to_string(), "could not reach the leaderboard");
        let refused = ApiError::Refused {
            code: "name_taken".into(),
            message: "that name is already taken".into(),
        };
        assert!(refused.is("name_taken") && !refused.is_temporary());
        assert_eq!(refused.to_string(), "that name is already taken");
        assert!(!ApiError::Protocol("x".into()).to_string().is_empty());
    }

    #[test]
    fn server_json_maps_onto_the_types() {
        let submitted: Submitted = serde_json::from_str(
            r#"{"name":"Vlad","date":"2026-11-29","score":18446744073709551615,"level":9,
                "seconds":251,"improved":true,"best":12,"rank":3,"allTimeBest":40,"extra":1}"#,
        )
        .expect("valid");
        assert_eq!(submitted.score, u64::MAX);
        assert_eq!((submitted.rank, submitted.all_time_best), (3, 40));
        let top: Top =
            serde_json::from_str(r#"{"board":"daily","date":null,"entries":[],"me":null}"#)
                .expect("valid");
        assert!(top.entries.is_empty() && top.me.is_none());
        let registered: Registered = serde_json::from_str(
            r#"{"name":"V","key":"k","recoveryCode":"AAAAA-BBBBB-CCCCC-DDDDD"}"#,
        )
        .expect("valid");
        assert_eq!(registered.recovery_code, "AAAAA-BBBBB-CCCCC-DDDDD");
    }
}
