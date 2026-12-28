//! Claude plan limits, from the endpoint behind Claude Code's /usage.

use super::fixed;
use crate::{process::output_with, service::{Never, Service, channel}};
use jiff::Timestamp;
use serde_json::Value;
use std::{fs, path::Path, time::Duration};
use tokio::sync::mpsc::UnboundedReceiver;

const INTERVAL: Duration = Duration::from_secs(60);
/// `-q`: a trace option in ~/.curlrc would write the token down. The last line is the status code.
const CURL: [&str; 14] = [
    "-q", "--silent", "--proto", "=https", "--max-time", "15", "--write-out", "\n%{http_code}",
    "--header", "anthropic-beta: oauth-2025-04-20", "--config", "-", "--", "https://api.anthropic.com/api/oauth/usage",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity { Normal, Warning, Critical }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    pub percent: u32,
    /// The epoch when nothing was used yet.
    pub resets: Timestamp,
    pub severity: Severity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// Claude Code's token is missing or expired.
    Login,
    Offline,
}

/// After a failure the last good numbers stay, with the problem beside them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Claude {
    /// The five-hour window.
    pub session: Option<Limit>,
    pub week: Option<Limit>,
    /// Shares of the week: name, percent.
    pub sources: Vec<(String, u32)>,
    pub plan: String,
    pub updated: Option<Timestamp>,
    pub problem: Option<Problem>,
}

pub fn live() -> Service<Claude> {
    let (service, publisher, _) = channel();
    tokio::spawn(async move {
        let mut last = Claude::default();
        loop {
            poll(&mut last).await;
            publisher.set(last.clone());
            tokio::time::sleep(INTERVAL).await;
        }
    });
    service
}

/// The token is read again every time and never refreshed: that would take Claude Code's own refresh token away.
async fn poll(last: &mut Claude) {
    let file = std::env::home_dir().unwrap_or_default().join(".claude/.credentials.json");
    let (plan, token) = credentials(&read(&file), Timestamp::now());
    if !plan.is_empty() {
        last.plan = plan;
    }
    let answer = match token {
        None => Err(Problem::Login),
        // curl's own words are dropped: they may quote the line with the token
        Some(token) => output_with("curl", &CURL, &secret_options(&token)).await.map_err(|_| Problem::Offline).and_then(|answer| parse(&answer)),
    };
    match answer {
        Ok(limits) => *last = Claude { plan: std::mem::take(&mut last.plan), updated: Some(Timestamp::now()), ..limits },
        Err(problem) => last.problem = Some(problem),
    }
}

fn read(file: &Path) -> Value {
    fs::read_to_string(file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

/// (plan, access token). No token: it is missing, expired, or not one that can stand in a curl config.
fn credentials(file: &Value, now: Timestamp) -> (String, Option<String>) {
    let oauth = &file["claudeAiOauth"];
    let expires = oauth["expiresAt"].as_f64().unwrap_or(0.0);
    let token = oauth["accessToken"].as_str().filter(|token| {
        !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_graphic() && byte != b'"' && byte != b'\\') && expires > now.as_millisecond() as f64
    });
    (oauth["subscriptionType"].as_str().unwrap_or_default().to_owned(), token.map(str::to_owned))
}

/// Goes through stdin. The endpoint turns any other client away with 429.
fn secret_options(token: &str) -> String {
    format!("header = \"Authorization: Bearer {token}\"\nuser-agent = \"claude-code/2.1.283\"\n")
}

/// The body, then the status code on a line of its own.
fn parse(answer: &str) -> Result<Claude, Problem> {
    let (body, status) = answer.rsplit_once('\n').ok_or(Problem::Offline)?;
    match status {
        "200" => serde_json::from_str(body).ok().and_then(|data| limits(&data)).ok_or(Problem::Offline),
        "401" | "403" => Err(Problem::Login),
        _ => Err(Problem::Offline),
    }
}

/// `None`: not the answer we know.
fn limits(data: &Value) -> Option<Claude> {
    let sources = data["seven_day_breakdown"]["rows"].as_array().into_iter().flatten()
        .filter_map(|row| Some((row, row["percent"].as_f64().filter(|percent| *percent > 0.0)?)))
        .map(|(row, percent)| Some((row["display_name"].as_str()?.to_owned(), percent.round() as u32)));
    data.is_object().then_some(())?;
    Some(Claude {
        session: window(data, "five_hour", "session")?, week: window(data, "seven_day", "weekly_all")?,
        sources: sources.collect::<Option<_>>()?, ..Claude::default()
    })
}

/// `Some(None)`: the plan has no such limit.
fn window(data: &Value, key: &str, kind: &str) -> Option<Option<Limit>> {
    let limit = &data[key];
    if limit["utilization"].is_null() {
        return Some(None);
    }
    let severity = data["limits"].as_array().into_iter().flatten().find(|item| item["kind"] == kind).and_then(|item| item["severity"].as_str());
    Some(Some(Limit {
        percent: limit["utilization"].as_f64()?.round() as u32,
        resets: if limit["resets_at"].is_null() { Timestamp::UNIX_EPOCH } else { limit["resets_at"].as_str()?.parse().ok()? },
        severity: match severity { Some("critical") => Severity::Critical, Some("warning") => Severity::Warning, _ => Severity::Normal },
    }))
}

pub fn mock() -> (Service<Claude>, UnboundedReceiver<Never>) {
    let now = Timestamp::now();
    fixed(Some(Claude {
        session: Some(Limit { percent: 63, resets: now + jiff::SignedDuration::from_mins(138), severity: Severity::Normal }),
        week: Some(Limit { percent: 38, resets: now + jiff::SignedDuration::from_hours(101), severity: Severity::Normal }),
        sources: vec![("Coding".into(), 54), ("Review".into(), 28), ("Planning".into(), 18)], plan: "pro".into(), updated: Some(now), problem: None,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_token() {
        let now: Timestamp = "2026-10-01T10:00:00Z".parse().unwrap();
        let of = |oauth: Value| credentials(&json!({ "claudeAiOauth": oauth }), now);
        assert_eq!(of(json!({ "accessToken": "mock", "expiresAt": 9999999999999u64, "subscriptionType": "pro" })), ("pro".into(), Some("mock".into())));
        assert_eq!(of(json!({ "accessToken": "mock", "expiresAt": 1000, "subscriptionType": "max" })), ("max".into(), None), "expired");
        assert_eq!(of(json!({ "accessToken": "mo\"ck\nurl = x", "expiresAt": 9999999999999u64 })).1, None, "not ours to put into a config");
        for broken in [Value::Null, json!([]), json!({ "accessToken": "", "expiresAt": 9999999999999u64 }), json!({ "accessToken": "mock" })] {
            assert_eq!(of(broken).1, None);
        }
        assert_eq!(credentials(&read(Path::new("/no/such/file")), now), (String::new(), None));
    }

    #[test]
    fn answers() {
        let body = r#"{
            "five_hour": {"utilization": 36.4, "resets_at": "2026-10-01T12:20:00.123456+00:00"},
            "seven_day": {"utilization": 81, "resets_at": null},
            "limits": [{"kind": "session", "severity": null}, {"kind": "weekly_all", "severity": "warning"}],
            "seven_day_breakdown": {"rows": [{"display_name": "Coding", "percent": 54}, {"percent": 0}]}
        }"#;
        let claude = parse(&format!("{body}\n200")).unwrap();
        assert_eq!(claude.session, Some(Limit { percent: 36, resets: "2026-10-01T12:20:00.123456Z".parse().unwrap(), severity: Severity::Normal }));
        assert_eq!(claude.week, Some(Limit { percent: 81, resets: Timestamp::UNIX_EPOCH, severity: Severity::Warning }));
        assert_eq!((claude.sources, claude.problem), (vec![("Coding".into(), 54)], None));
        assert_eq!(parse("{}\n200"), Ok(Claude::default()), "a plan without limits");
        assert_eq!(parse("{\"error\":{}}\n401"), Err(Problem::Login));
        let bad_date = r#"{"five_hour":{"utilization":1,"resets_at":"bad"}}"#;
        for broken in [&format!("{bad_date}\n200"), "[]\n200", "<html>\n200", "{}\n429", "\n000", ""] {
            assert_eq!(parse(broken), Err(Problem::Offline), "{broken}");
        }
    }

    /// The real curl reads the header from stdin and shows it to nobody but the server: here, a socket of this test.
    #[tokio::test]
    async fn the_token_goes_through_stdin() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut args = CURL.map(str::to_owned);
        args[3] = "=http".into();
        args[13] = format!("http://{}", server.local_addr().unwrap());
        assert!(!args.iter().any(|arg| arg.contains("mock-token")));
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let options = secret_options("mock-token");
        let serve = async {
            let (mut socket, _) = server.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let length = socket.read(&mut request).await.unwrap();
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await.unwrap();
            String::from_utf8_lossy(&request[..length]).to_lowercase()
        };
        let (answer, request) = tokio::join!(output_with("curl", &args, &options), serve);
        assert_eq!(answer.unwrap(), "{}\n200");
        for header in ["authorization: bearer mock-token", "anthropic-beta: oauth-2025-04-20", "user-agent: claude-code/"] {
            assert!(request.contains(header), "{header}");
        }
    }
}
