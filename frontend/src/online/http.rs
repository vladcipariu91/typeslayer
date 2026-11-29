//! The real [`Api`]: JSON over HTTPS to the Cloud Function.

use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use ureq::Agent;

use super::{Api, ApiError, Board, Daily, NewCode, Recovered, Registered, Submitted, Top};

/// A request that takes longer than this is treated as offline.
const TIMEOUT: Duration = Duration::from_secs(10);
/// Responses are small; anything larger is not from our server.
const MAX_RESPONSE_BYTES: u64 = 256 * 1024;

pub struct HttpApi {
    base: String,
    agent: Agent,
}

#[derive(Deserialize)]
struct Refusal {
    error: String,
    #[serde(default)]
    message: String,
}

impl HttpApi {
    /// `base` is the function's address, e.g.
    /// `https://europe-west1-myproject.cloudfunctions.net/api`. Returns
    /// `None` unless it is an http(s) URL.
    pub fn new(base: &str) -> Option<Self> {
        let base = base.trim().trim_end_matches('/');
        if !(base.starts_with("https://") || base.starts_with("http://")) || base.len() < 10 {
            return None;
        }
        let agent: Agent = Agent::config_builder()
            .timeout_global(Some(TIMEOUT))
            // Read refusals (4xx) as bodies instead of bare errors.
            .http_status_as_error(false)
            .user_agent(concat!("typeslayer/", env!("CARGO_PKG_VERSION")))
            .build()
            .into();
        Some(Self {
            base: base.to_string(),
            agent,
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}/v1/{path}", self.base)
    }

    fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T, ApiError> {
        let mut request = self.agent.get(self.url(path));
        for (name, value) in query {
            request = request.query(*name, *value);
        }
        read(request.call())
    }

    fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        body: serde_json::Value,
    ) -> Result<T, ApiError> {
        read(self.agent.post(self.url(path)).send_json(body))
    }
}

fn read<T: DeserializeOwned>(
    response: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
) -> Result<T, ApiError> {
    let mut response = response.map_err(|error| ApiError::Offline(error.to_string()))?;
    let status = response.status().as_u16();
    let text = response
        .body_mut()
        .with_config()
        .limit(MAX_RESPONSE_BYTES)
        .read_to_string()
        .map_err(|error| ApiError::Offline(error.to_string()))?;
    if (200..300).contains(&status) {
        return serde_json::from_str(&text).map_err(|error| ApiError::Protocol(error.to_string()));
    }
    match serde_json::from_str::<Refusal>(&text) {
        Ok(refusal) => Err(ApiError::Refused {
            code: refusal.error,
            message: if refusal.message.is_empty() {
                format!("the leaderboard refused the request ({status})")
            } else {
                refusal.message
            },
        }),
        // Not our server's JSON: a proxy error page, a captive portal...
        Err(_) if status >= 500 => Err(ApiError::Offline(format!("server error {status}"))),
        Err(_) => Err(ApiError::Protocol(format!("unexpected status {status}"))),
    }
}

impl Api for HttpApi {
    fn daily(&self) -> Result<Daily, ApiError> {
        self.get("daily", &[])
    }

    fn register(&self, name: &str) -> Result<Registered, ApiError> {
        self.post("register", json!({ "name": name }))
    }

    fn recover(&self, name: &str, recovery_code: &str) -> Result<Recovered, ApiError> {
        self.post(
            "recover",
            json!({ "name": name, "recoveryCode": recovery_code }),
        )
    }

    fn new_recovery_code(&self, key: &str) -> Result<NewCode, ApiError> {
        self.post("recovery-code", json!({ "key": key }))
    }

    fn submit(&self, key: &str, date: &str, replay: &str) -> Result<Submitted, ApiError> {
        self.post(
            "submit",
            json!({ "key": key, "date": date, "replay": replay }),
        )
    }

    fn top(&self, board: Board, name: Option<&str>) -> Result<Top, ApiError> {
        let mut query = vec![(
            "board",
            match board {
                Board::Daily => "daily",
                Board::AllTime => "alltime",
            },
        )];
        if let Some(name) = name {
            query.push(("name", name));
        }
        self.get("top", &query)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_http_urls_are_accepted() {
        assert!(HttpApi::new("https://europe-west1-x.cloudfunctions.net/api").is_some());
        assert!(HttpApi::new("  http://127.0.0.1:8787/  ").is_some());
        for bad in [
            "",
            "   ",
            "ftp://x.example/api",
            "example.com/api",
            "https://",
        ] {
            assert!(HttpApi::new(bad).is_none(), "{bad:?}");
        }
        let api = HttpApi::new("http://127.0.0.1:8787///").expect("valid");
        assert_eq!(api.url("daily"), "http://127.0.0.1:8787/v1/daily");
    }

    #[test]
    fn an_unreachable_server_is_offline_not_a_panic() {
        // Port 9 (discard) on localhost: nothing listens there.
        let api = HttpApi::new("http://127.0.0.1:9").expect("valid");
        assert!(matches!(api.daily(), Err(ApiError::Offline(_))));
        assert!(matches!(api.register("vlad"), Err(ApiError::Offline(_))));
    }
}
