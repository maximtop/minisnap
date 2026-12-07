use super::*;
use crate::config::MemorySecretStore;
use base64::Engine;
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

async fn read_http_request(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 2048];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);

        if let Some(position) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            let header_end = position + 4;
            let headers = String::from_utf8_lossy(&buffer[..header_end]).to_string();
            let content_length = headers
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse::<usize>().ok())
                        .flatten()
                })
                .unwrap_or(0);

            if buffer.len() >= header_end + content_length {
                break;
            }
        }
    }

    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

async fn start_token_server(status: &str, body: &str) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("the mock token server binds");
    let address = listener
        .local_addr()
        .expect("the mock server has an address");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&requests);
    let status = status.to_string();
    let body = body.to_string();

    tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let request = read_http_request(&mut socket)
            .await
            .expect("the token request is readable");
        recorded
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push(request);

        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = socket.write_all(response.as_bytes()).await;
        let _ = socket.flush().await;
    });

    (format!("http://{address}/token"), requests)
}

fn header_value<'a>(request: &'a str, name: &str) -> Option<&'a str> {
    request.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn basic_auth(client_id: &str, secret: &str) -> String {
    let encoded = base64::engine::general_purpose::STANDARD.encode(format!("{client_id}:{secret}"));
    format!("Basic {encoded}")
}

fn parse_query(url: &str) -> HashMap<String, String> {
    url::Url::parse(url)
        .expect("the authorization URL parses")
        .query_pairs()
        .into_owned()
        .collect()
}

fn spawn_callback(
    redirect_uri: &str,
    query: String,
    captured: Arc<Mutex<String>>,
) -> std::thread::JoinHandle<()> {
    let address: SocketAddr = redirect_uri
        .trim_start_matches("http://")
        .trim_end_matches("/callback")
        .parse()
        .expect("the redirect URI carries a socket address");

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        let Ok(mut stream) = std::net::TcpStream::connect(address) else {
            return;
        };
        let request = format!(
            "GET /callback?{query} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
        );
        let _ = stream.write_all(request.as_bytes());
        let mut response = String::new();
        let _ = stream.read_to_string(&mut response);
        *captured
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = response;
    })
}

/// Connect and drop, request a favicon, send garbage, then deliver the real callback.
fn spawn_stray_connections(
    redirect_uri: &str,
    state: &str,
    captured: Arc<Mutex<Vec<String>>>,
) -> std::thread::JoinHandle<()> {
    let address: SocketAddr = redirect_uri
        .trim_start_matches("http://")
        .trim_end_matches("/callback")
        .parse()
        .expect("the redirect URI carries a socket address");
    let state = state.to_string();

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        let _ = std::net::TcpStream::connect(address);

        if let Ok(mut stream) = std::net::TcpStream::connect(address) {
            let request = format!(
                "GET /favicon.ico HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(request.as_bytes());
            let mut response = String::new();
            let _ = stream.read_to_string(&mut response);
        }

        if let Ok(mut stream) = std::net::TcpStream::connect(address) {
            let _ = stream.write_all(b"not an http request");
        }

        std::thread::sleep(Duration::from_millis(20));
        if let Ok(mut stream) = std::net::TcpStream::connect(address) {
            let request = format!(
                "GET /callback?code=auth-code&state={state} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(request.as_bytes());
            let mut response = String::new();
            let _ = stream.read_to_string(&mut response);
            captured
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(response);
        }
    })
}

/// Send several callback queries, in order, and collect their responses.
fn spawn_requests(
    redirect_uri: &str,
    queries: Vec<String>,
    captured: Arc<Mutex<Vec<String>>>,
) -> std::thread::JoinHandle<()> {
    let address: SocketAddr = redirect_uri
        .trim_start_matches("http://")
        .trim_end_matches("/callback")
        .parse()
        .expect("the redirect URI carries a socket address");

    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(20));
        for query in queries {
            let Ok(mut stream) = std::net::TcpStream::connect(address) else {
                return;
            };
            let request = format!(
                "GET /callback?{query} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n"
            );
            let _ = stream.write_all(request.as_bytes());
            let mut response = String::new();
            let _ = stream.read_to_string(&mut response);
            captured
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(response);
        }
    })
}

#[tokio::test]
async fn test_authorize_loopback_pkce_exchanges_code_and_persists_tokens() {
    let (token_url, requests) = start_token_server(
            "200 OK",
            r#"{"access_token":"access-one","token_type":"Bearer","expires_in":3600,"refresh_token":"refresh-one"}"#,
        )
        .await;

    let secrets = MemorySecretStore::new();
    let auth_url = Arc::new(Mutex::new(String::new()));
    let callback_response = Arc::new(Mutex::new(String::new()));
    let auth_url_slot = Arc::clone(&auth_url);
    let response_slot = Arc::clone(&callback_response);
    let callback_handle = Arc::new(Mutex::new(None));
    let handle_slot = Arc::clone(&callback_handle);

    let tokens = authorize_loopback_with_browser(
        "client.apps.googleusercontent.com",
        Some("direct-secret"),
        &OAuthEndpoints {
            auth_url: GOOGLE_AUTH_URL.to_string(),
            token_url,
        },
        Duration::from_secs(5),
        &secrets,
        move |url| {
            let parsed = url::Url::parse(url).expect("the authorization URL parses");
            let parameters: HashMap<String, String> = parsed.query_pairs().into_owned().collect();
            let redirect = parameters
                .get("redirect_uri")
                .expect("the redirect URI is present")
                .clone();
            let state = parameters
                .get("state")
                .expect("the CSRF state is present")
                .clone();
            *auth_url_slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = url.to_string();
            let handle = spawn_callback(
                redirect.as_str(),
                format!("code=auth-code&state={state}"),
                response_slot,
            );
            *handle_slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
            Ok(())
        },
    )
    .await
    .expect("the authorization succeeds");

    if let Some(handle) = callback_handle
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
    {
        handle.join().expect("the callback thread finishes");
    }

    assert_eq!(tokens.access_token, "access-one");
    assert_eq!(tokens.refresh_token.as_deref(), Some("refresh-one"));
    assert_eq!(
        secrets
            .get(SecretKey::GDriveAccessToken)
            .expect("the access token reads"),
        Some("access-one".to_string())
    );
    assert_eq!(
        secrets
            .get(SecretKey::GDriveRefreshToken)
            .expect("the refresh token reads"),
        Some("refresh-one".to_string())
    );

    let authorization_url = auth_url
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    assert!(
        authorization_url.starts_with(GOOGLE_AUTH_URL),
        "unexpected authorization URL {authorization_url}"
    );
    let parameters = parse_query(&authorization_url);
    assert_eq!(
        parameters.get("code_challenge_method").map(String::as_str),
        Some("S256")
    );
    assert_eq!(
        parameters.get("scope").map(String::as_str),
        Some(GOOGLE_DRIVE_FILE_SCOPE)
    );
    assert_eq!(
        parameters.get("access_type").map(String::as_str),
        Some("offline")
    );
    assert_eq!(
        parameters.get("prompt").map(String::as_str),
        Some("consent")
    );

    let response = callback_response
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    assert!(
        response.starts_with("HTTP/1.1 200 OK"),
        "unexpected callback response {response}"
    );
    assert!(
        response.contains("Authorization complete. You can close this window."),
        "the callback must explain the result: {response}"
    );

    let requests = requests
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    assert_eq!(requests.len(), 1, "exactly one token request is sent");
    let request = &requests[0];
    assert!(request.contains("grant_type=authorization_code"));
    assert!(request.contains("code=auth-code"));
    assert!(request.contains("code_verifier="));
    assert_eq!(
        header_value(request, "authorization"),
        Some(basic_auth("client.apps.googleusercontent.com", "direct-secret").as_str())
    );
}

async fn run_authorization_sequence(
    build_queries: impl FnOnce(&str) -> Vec<String>,
) -> (Result<OAuthTokenSet, UploadError>, Vec<String>) {
    let secrets = MemorySecretStore::new();
    let responses = Arc::new(Mutex::new(Vec::new()));
    let slot = Arc::clone(&responses);
    let callback_handle = Arc::new(Mutex::new(None));
    let handle_slot = Arc::clone(&callback_handle);

    let result = authorize_loopback_with_timeouts(
        "client.apps.googleusercontent.com",
        None,
        &OAuthEndpoints {
            auth_url: GOOGLE_AUTH_URL.to_string(),
            token_url: "http://127.0.0.1:1/token".to_string(),
        },
        Duration::from_secs(5),
        Duration::from_millis(120),
        &secrets,
        move |url| {
            let parameters = parse_query(url);
            let redirect = parameters
                .get("redirect_uri")
                .expect("the redirect URI is present")
                .clone();
            let state = parameters
                .get("state")
                .expect("the CSRF state is present")
                .clone();
            let queries = build_queries(&state);
            let handle = spawn_requests(redirect.as_str(), queries, slot);
            *handle_slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
            Ok(())
        },
    )
    .await;

    if let Some(handle) = callback_handle
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
    {
        handle.join().expect("the callback thread finishes");
    }

    let responses = responses
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    (result, responses)
}

#[tokio::test]
async fn test_authorize_loopback_rejects_state_mismatch_and_oauth_error() {
    let (result, responses) = run_authorization_sequence(|state| {
        vec![
            "error=access_denied&state=wrong-state".to_string(),
            "code=auth-code&state=not-the-expected-state".to_string(),
            format!("error=access_denied&state={state}"),
        ]
    })
    .await;

    assert!(
        matches!(&result, Err(UploadError::Auth(message)) if message.contains("denied")),
        "an OAuth error with the right state must be reported as an auth error: {result:?}"
    );
    assert_eq!(
        responses.len(),
        3,
        "every stray callback must be answered before the real one arrives"
    );
    for response in &responses {
        assert!(
            response.starts_with("HTTP/1.1 400 Bad Request"),
            "an invalid callback answers with 400: {response}"
        );
    }
}

#[tokio::test]
async fn test_authorize_loopback_ignores_preconnect_favicon_and_stray_connections() {
    let (token_url, _requests) = start_token_server(
        "200 OK",
        r#"{"access_token":"access-one","token_type":"Bearer","expires_in":3600}"#,
    )
    .await;

    let secrets = MemorySecretStore::new();
    let responses = Arc::new(Mutex::new(Vec::new()));
    let slot = Arc::clone(&responses);
    let held_connection = Arc::new(Mutex::new(None));
    let held_slot = Arc::clone(&held_connection);
    let callback_handle = Arc::new(Mutex::new(None));
    let handle_slot = Arc::clone(&callback_handle);
    let started = std::time::Instant::now();

    let tokens = authorize_loopback_with_timeouts(
        "client.apps.googleusercontent.com",
        Some("direct-secret"),
        &OAuthEndpoints {
            auth_url: GOOGLE_AUTH_URL.to_string(),
            token_url,
        },
        Duration::from_secs(10),
        Duration::from_millis(120),
        &secrets,
        move |url| {
            let parameters = parse_query(url);
            let redirect = parameters
                .get("redirect_uri")
                .expect("the redirect URI is present")
                .clone();
            let state = parameters
                .get("state")
                .expect("the CSRF state is present")
                .clone();
            let address: SocketAddr = redirect
                .trim_start_matches("http://")
                .trim_end_matches("/callback")
                .parse()
                .expect("the redirect URI carries a socket address");

            // Hold a silent connection open until the flow finishes: the
            // per-connection read deadline must recover instead of stalling.
            *held_slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) =
                std::net::TcpStream::connect(address).ok();

            let handle = spawn_stray_connections(redirect.as_str(), &state, slot);
            *handle_slot
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(handle);
            Ok(())
        },
    )
    .await
    .expect("stray connections must not break the authorization");
    let elapsed = started.elapsed();

    if let Some(handle) = callback_handle
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .take()
    {
        handle.join().expect("the callback thread finishes");
    }
    drop(
        held_connection
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take(),
    );

    assert_eq!(tokens.access_token, "access-one");
    let responses = responses
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    assert!(
        responses
            .last()
            .is_some_and(|response| response.starts_with("HTTP/1.1 200 OK")),
        "the real callback must answer with 200: {responses:?}"
    );
    assert!(
        elapsed < Duration::from_secs(2),
        "a silent preconnect must not stall the loopback listener: {elapsed:?}"
    );
}

#[tokio::test]
async fn test_refresh_access_token_updates_tokens_and_rejects_missing_or_invalid_refresh() {
    let (token_url, requests) = start_token_server(
            "200 OK",
            r#"{"access_token":"access-two","token_type":"Bearer","expires_in":3600,"refresh_token":"refresh-two"}"#,
        )
        .await;

    let secrets = MemorySecretStore::new();
    secrets
        .set(SecretKey::GDriveRefreshToken, "refresh-one")
        .expect("the refresh token is stored");
    secrets
        .set(SecretKey::GDriveClientSecret, "stored-secret")
        .expect("the client secret is stored");

    let access = refresh_access_token(
        "client.apps.googleusercontent.com",
        None,
        &OAuthEndpoints {
            auth_url: GOOGLE_AUTH_URL.to_string(),
            token_url,
        },
        &secrets,
    )
    .await
    .expect("the refresh succeeds");

    assert_eq!(access, "access-two");
    assert_eq!(
        secrets
            .get(SecretKey::GDriveAccessToken)
            .expect("the access token reads"),
        Some("access-two".to_string())
    );
    assert_eq!(
        secrets
            .get(SecretKey::GDriveRefreshToken)
            .expect("the rotated refresh token reads"),
        Some("refresh-two".to_string())
    );

    let requests = requests
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .clone();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].contains("grant_type=refresh_token"));
    assert!(requests[0].contains("refresh_token=refresh-one"));
    assert_eq!(
        header_value(&requests[0], "authorization"),
        Some(basic_auth("client.apps.googleusercontent.com", "stored-secret").as_str()),
        "the stored client secret must be used when no override is typed"
    );

    let empty = MemorySecretStore::new();
    let missing = refresh_access_token(
        "client.apps.googleusercontent.com",
        None,
        &OAuthEndpoints::default(),
        &empty,
    )
    .await;
    assert!(
        matches!(missing, Err(UploadError::Auth(_))),
        "a missing refresh token must be an auth error"
    );

    let (rejected_url, _requests) = start_token_server(
        "400 Bad Request",
        r#"{"error":"invalid_grant","error_description":"the token was revoked"}"#,
    )
    .await;
    let secrets = MemorySecretStore::new();
    secrets
        .set(SecretKey::GDriveRefreshToken, "revoked-refresh")
        .expect("the refresh token is stored");

    let rejected = refresh_access_token(
        "client.apps.googleusercontent.com",
        None,
        &OAuthEndpoints {
            auth_url: GOOGLE_AUTH_URL.to_string(),
            token_url: rejected_url,
        },
        &secrets,
    )
    .await;
    assert!(
        rejected.is_err(),
        "a rejected refresh must not return a token"
    );
}

#[test]
fn test_disconnect_google_drive_removes_tokens_but_keeps_client_secret() {
    let secrets = MemorySecretStore::new();
    secrets
        .set(SecretKey::GDriveAccessToken, "access")
        .expect("the access token is stored");
    secrets
        .set(SecretKey::GDriveRefreshToken, "refresh")
        .expect("the refresh token is stored");
    secrets
        .set(SecretKey::GDriveClientSecret, "client-secret")
        .expect("the client secret is stored");

    assert!(
        has_gdrive_tokens(&secrets).expect("reading the token state succeeds"),
        "tokens make the account connected"
    );

    disconnect_google_drive(&secrets).expect("disconnecting succeeds");

    assert_eq!(
        secrets
            .get(SecretKey::GDriveAccessToken)
            .expect("the access token reads"),
        None
    );
    assert_eq!(
        secrets
            .get(SecretKey::GDriveRefreshToken)
            .expect("the refresh token reads"),
        None
    );
    assert_eq!(
        secrets
            .get(SecretKey::GDriveClientSecret)
            .expect("the client secret reads"),
        Some("client-secret".to_string()),
        "disconnecting must keep the client secret"
    );
    assert!(
        !has_gdrive_tokens(&secrets).expect("reading the token state succeeds"),
        "no tokens means the account is disconnected"
    );

    secrets
        .set(SecretKey::GDriveAccessToken, "only-access")
        .expect("the access token is stored");
    assert!(
        has_gdrive_tokens(&secrets).expect("reading the token state succeeds"),
        "an access token alone also counts as connected"
    );
}

#[test]
fn test_redact_secrets_removes_bearer_tokens_and_secret_values() {
    let message = "Authorization: Bearer access-token-123; refresh=refresh-token-456; secret=client-secret-789";
    let redacted = redact_secrets(
        message,
        &["access-token-123", "refresh-token-456", "client-secret-789"],
    );

    assert!(!redacted.contains("access-token-123"), "{redacted}");
    assert!(!redacted.contains("refresh-token-456"), "{redacted}");
    assert!(!redacted.contains("client-secret-789"), "{redacted}");
    assert!(
        redacted.contains("[REDACTED]"),
        "the redaction marker must be present: {redacted}"
    );

    assert_eq!(
        redact_secrets("Bearer unknown-token", &[]),
        "Bearer [REDACTED]"
    );
    assert_eq!(redact_secrets("nothing to hide", &[""]), "nothing to hide");
}
