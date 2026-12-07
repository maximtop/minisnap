use super::*;
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Clone)]
struct RecordedRequest {
    target: String,
    headers: Vec<(String, String)>,
}

impl RecordedRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

struct MockServer {
    base_url: String,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

impl MockServer {
    fn requests(&self) -> Vec<RecordedRequest> {
        self.requests
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }
}

fn read_request(stream: &mut TcpStream) -> RecordedRequest {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        let read = stream.read(&mut chunk).expect("the request is readable");
        assert!(read > 0, "the request ended before its headers");
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break position + 4;
        }
    };

    let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
    let mut lines = head.lines();
    let request_line = lines.next().expect("the request has a request line");
    let target = request_line
        .split_whitespace()
        .nth(1)
        .expect("the request has a target")
        .to_string();
    let headers = lines
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            Some((key.trim().to_string(), value.trim().to_string()))
        })
        .collect();

    RecordedRequest { target, headers }
}

fn start_server(status: u16, body: &str) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("the mock server binds");
    let address = listener.local_addr().expect("the server has an address");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&requests);
    let body = body.to_string();

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                break;
            };
            let request = read_request(&mut stream);
            recorded
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(request);

            let response = format!(
                "HTTP/1.1 {status} Status\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes());
            let _ = stream.flush();
        }
    });

    MockServer {
        base_url: format!("http://{address}"),
        requests,
    }
}

fn start_slow_server(delay: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("the mock server binds");
    let address = listener.local_addr().expect("the server has an address");

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                break;
            };
            let _ = read_request(&mut stream);
            std::thread::sleep(delay);
        }
    });

    format!("http://{address}")
}

fn zip_asset() -> Value {
    json!({
        "name": "minisnap.app.zip",
        "browser_download_url": "https://example.com/minisnap.app.zip",
        "size": 1024,
        "digest": "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    })
}

fn release(tag: &str, draft: bool, prerelease: bool, assets: Vec<Value>) -> Value {
    json!({
        "tag_name": tag,
        "draft": draft,
        "prerelease": prerelease,
        "assets": assets
    })
}

fn select(json: Value, channel: UpdateChannel, current: &str) -> Option<Release> {
    let releases: Vec<FeedRelease> =
        serde_json::from_value(json).expect("the fixture has the feed shape");
    select_release(
        &releases,
        channel,
        &AppVersion::parse(current).expect("the current version parses"),
    )
}

#[test]
fn test_stable_skips_drafts_and_prereleases() {
    let releases = json!([
        release("v0.3.0", true, false, vec![zip_asset()]),
        release("v0.4.0-nightly.20261204.1", false, true, vec![zip_asset()]),
        release("v0.2.0", false, false, vec![zip_asset()]),
        release("v0.1.0", false, false, vec![zip_asset()])
    ]);

    let selected =
        select(releases, UpdateChannel::Stable, "0.1.0").expect("the stable release is selected");

    assert_eq!(selected.version, AppVersion::parse("0.2.0").expect("valid"));
}

#[test]
fn test_nightly_selects_highest_eligible_version() {
    let releases = json!([
        release("v0.2.0-nightly.20261204.1", false, true, vec![zip_asset()]),
        release("v0.1.5", false, false, vec![zip_asset()]),
        release("v0.2.0-nightly.20261206.2", false, true, vec![zip_asset()]),
        release("v0.2.0-nightly.20261205.9", false, true, vec![zip_asset()])
    ]);

    let selected =
        select(releases, UpdateChannel::Nightly, "0.1.0").expect("the newest nightly is selected");

    assert_eq!(
        selected.version,
        AppVersion::parse("0.2.0-nightly.20261206.2").expect("valid")
    );
}

#[test]
fn test_nightly_accepts_a_newer_stable_release() {
    let releases = json!([
        release("v0.2.0-nightly.20261206.2", false, true, vec![zip_asset()]),
        release("v0.3.0", false, false, vec![zip_asset()])
    ]);

    let selected = select(releases, UpdateChannel::Nightly, "0.1.0")
        .expect("a stable release is eligible on the nightly channel");

    assert_eq!(selected.version, AppVersion::parse("0.3.0").expect("valid"));
}

#[test]
fn test_missing_zip_skips_release() {
    let tarball = json!({
        "name": "minisnap.tar.gz",
        "browser_download_url": "https://example.com/minisnap.tar.gz",
        "size": 1024
    });
    let releases = json!([release("v0.2.0", false, false, vec![tarball])]);

    assert_eq!(select(releases, UpdateChannel::Stable, "0.1.0"), None);
}

#[test]
fn test_older_or_equal_returns_none() {
    let releases = json!([
        release("v0.2.0", false, false, vec![zip_asset()]),
        release("v0.1.0", false, false, vec![zip_asset()])
    ]);

    assert_eq!(select(releases, UpdateChannel::Stable, "0.2.0"), None);
}

#[test]
fn test_invalid_tag_skips_release() {
    let releases = json!([release("not-a-version", false, false, vec![zip_asset()])]);

    assert_eq!(select(releases, UpdateChannel::Nightly, "0.1.0"), None);
}

#[tokio::test]
async fn test_feed_sends_expected_query_and_headers() {
    let body = json!([release("v0.2.0", false, false, vec![zip_asset()])]).to_string();
    let server = start_server(200, &body);
    let feed = GitHubReleaseFeed::new(format!("{}/releases", server.base_url));

    let selected = feed
        .latest(
            UpdateChannel::Stable,
            &AppVersion::parse("0.1.0").expect("valid"),
        )
        .await
        .expect("the feed responds");

    assert!(selected.is_some(), "the newer release is selected");
    let requests = server.requests();
    assert_eq!(requests.len(), 1, "one feed request is sent");
    assert!(
        requests[0].target.starts_with("/releases?"),
        "unexpected target {}",
        requests[0].target
    );
    assert!(
        requests[0].target.contains("per_page=30"),
        "the feed must ask for 30 releases: {}",
        requests[0].target
    );
    assert_eq!(requests[0].header("user-agent"), Some("minisnap-updater"));
    assert_eq!(
        requests[0].header("accept"),
        Some("application/vnd.github+json")
    );
}

#[tokio::test]
async fn test_feed_http_error_is_reported() {
    let server = start_server(500, "{}");
    let feed = GitHubReleaseFeed::new(format!("{}/releases", server.base_url));

    let result = feed
        .latest(
            UpdateChannel::Stable,
            &AppVersion::parse("0.1.0").expect("valid"),
        )
        .await;

    assert!(
        matches!(result, Err(UpdateError::HttpStatus(500))),
        "a non-200 response must be reported before decoding: {result:?}"
    );
}

#[tokio::test]
async fn test_feed_timeout_is_reported() {
    let url = start_slow_server(Duration::from_secs(2));
    let feed =
        GitHubReleaseFeed::with_timeout(format!("{url}/releases"), Duration::from_millis(100));

    let result = feed
        .latest(
            UpdateChannel::Stable,
            &AppVersion::parse("0.1.0").expect("valid"),
        )
        .await;

    assert!(
        matches!(result, Err(UpdateError::Timeout)),
        "a feed that never answers must time out: {result:?}"
    );
}
