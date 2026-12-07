use std::collections::HashMap;
use std::time::Duration;

use oauth2::basic::BasicClient;
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, PkceCodeChallenge, RedirectUrl,
    RefreshToken, Scope, TokenResponse, TokenUrl,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::config::{SecretError, SecretKey, SecretStore};
use crate::upload::UploadError;
use crate::upload::redact_secrets;

/// Google authorization endpoint.
pub const GOOGLE_AUTH_URL: &str = "https://accounts.google.com/o/oauth2/v2/auth";
/// Google token endpoint.
pub const GOOGLE_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
/// Scope that limits access to files created by this app.
pub const GOOGLE_DRIVE_FILE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";
/// How long the loopback listener waits for the browser redirect.
pub const OAUTH_CALLBACK_TIMEOUT: Duration = Duration::from_secs(180);
/// Timeout applied to one OAuth HTTP request.
pub const OAUTH_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Overall timeout applied to one OAuth HTTP request.
pub const OAUTH_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

const CALLBACK_READ_TIMEOUT: Duration = Duration::from_secs(5);

const SUCCESS_HTML: &str = "Authorization complete. You can close this window.";
const FAILURE_HTML: &str = "Authorization failed. You can close this window.";
const NOT_FOUND_HTML: &str = "Not found.";

/// Endpoints used by the OAuth authorization code flow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthEndpoints {
    pub auth_url: String,
    pub token_url: String,
}

impl Default for OAuthEndpoints {
    fn default() -> Self {
        Self {
            auth_url: GOOGLE_AUTH_URL.to_string(),
            token_url: GOOGLE_TOKEN_URL.to_string(),
        }
    }
}

/// Tokens returned by a completed authorization or refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthTokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
}

/// Run the OAuth 2.0 PKCE loopback flow with the system browser.
pub async fn authorize_loopback(
    client_id: &str,
    client_secret: Option<&str>,
    secrets: &dyn SecretStore,
) -> Result<OAuthTokenSet, UploadError> {
    authorize_loopback_with_browser(
        client_id,
        client_secret,
        &OAuthEndpoints::default(),
        OAUTH_CALLBACK_TIMEOUT,
        secrets,
        |url| {
            webbrowser::open(url)
                .map(|_| ())
                .map_err(|err| err.to_string())
        },
    )
    .await
}

/// Run the OAuth 2.0 PKCE loopback flow against explicit endpoints.
pub async fn authorize_loopback_with_browser(
    client_id: &str,
    client_secret: Option<&str>,
    endpoints: &OAuthEndpoints,
    timeout: Duration,
    secrets: &dyn SecretStore,
    open_browser: impl FnOnce(&str) -> Result<(), String>,
) -> Result<OAuthTokenSet, UploadError> {
    authorize_loopback_with_timeouts(
        client_id,
        client_secret,
        endpoints,
        timeout,
        CALLBACK_READ_TIMEOUT,
        secrets,
        open_browser,
    )
    .await
}

/// Run the loopback flow with explicit overall and per-connection deadlines.
#[allow(clippy::too_many_arguments)]
async fn authorize_loopback_with_timeouts(
    client_id: &str,
    client_secret: Option<&str>,
    endpoints: &OAuthEndpoints,
    timeout: Duration,
    read_timeout: Duration,
    secrets: &dyn SecretStore,
    open_browser: impl FnOnce(&str) -> Result<(), String>,
) -> Result<OAuthTokenSet, UploadError> {
    let client_id = client_id.trim();
    if client_id.is_empty() {
        return Err(UploadError::Config(
            "the OAuth Client ID is missing".to_string(),
        ));
    }

    let client_secret = resolve_client_secret(client_secret, secrets)?;

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|err| UploadError::Transport(format!("the OAuth listener failed: {err}")))?;
    let port = listener
        .local_addr()
        .map_err(|err| UploadError::Transport(format!("the OAuth listener failed: {err}")))?
        .port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let client = BasicClient::new(ClientId::new(client_id.to_string()))
        .set_auth_uri(parse_auth_url(&endpoints.auth_url)?)
        .set_token_uri(parse_token_url(&endpoints.token_url)?)
        .set_redirect_uri(parse_redirect_url(&redirect_uri)?);
    let client = match client_secret.as_deref() {
        Some(secret) => client.set_client_secret(ClientSecret::new(secret.to_string())),
        None => client,
    };

    let (pkce_challenge, pkce_verifier) = PkceCodeChallenge::new_random_sha256();
    let (auth_url, csrf_token) = client
        .authorize_url(CsrfToken::new_random)
        .add_scope(Scope::new(GOOGLE_DRIVE_FILE_SCOPE.to_string()))
        .set_pkce_challenge(pkce_challenge)
        .add_extra_param("access_type", "offline")
        .add_extra_param("prompt", "consent")
        .url();

    open_browser(auth_url.as_str())
        .map_err(|err| UploadError::Auth(format!("the browser could not be opened: {err}")))?;

    let deadline = tokio::time::Instant::now() + timeout;
    let mut saw_state_mismatch = false;

    let code =
        loop {
            let accepted = tokio::time::timeout_at(deadline, listener.accept()).await;
            let (mut stream, _) = match accepted {
                Err(_) => {
                    return Err(UploadError::Auth(if saw_state_mismatch {
                        "the OAuth state did not match; the authorization was rejected".to_string()
                    } else {
                        "the authorization timed out before Google redirected back".to_string()
                    }));
                }
                Ok(Err(err)) => {
                    return Err(UploadError::Transport(format!(
                        "the OAuth listener failed: {err}"
                    )));
                }
                Ok(Ok(value)) => value,
            };

            let read_deadline = deadline.min(tokio::time::Instant::now() + read_timeout);
            let request =
                match tokio::time::timeout_at(read_deadline, read_callback_request(&mut stream))
                    .await
                {
                    Ok(Ok(request)) if !request.trim().is_empty() => request,
                    // A preconnect, a closed socket, or a slow stray client: keep waiting.
                    _ => continue,
                };

            let target = request
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or_default();
            if target != "/callback" && !target.starts_with("/callback?") {
                write_callback_response(&mut stream, "404 Not Found", NOT_FOUND_HTML).await;
                continue;
            }

            let parameters = callback_parameters(&request);

            // The CSRF state is checked before any OAuth error so a forged or
            // stale callback can never abort a legitimate authorization.
            if parameters.get("state").map(String::as_str) != Some(csrf_token.secret().as_str()) {
                write_callback_response(&mut stream, "400 Bad Request", FAILURE_HTML).await;
                saw_state_mismatch = true;
                continue;
            }

            if let Some(error) = parameters.get("error") {
                write_callback_response(&mut stream, "400 Bad Request", FAILURE_HTML).await;
                return Err(UploadError::Auth(redact_secrets(
                    &format!("Google Drive authorization was denied: {error}"),
                    &[],
                )));
            }

            let Some(code) = parameters.get("code").filter(|code| !code.is_empty()) else {
                write_callback_response(&mut stream, "400 Bad Request", FAILURE_HTML).await;
                return Err(UploadError::Auth(
                    "Google did not return an authorization code".to_string(),
                ));
            };

            write_callback_response(&mut stream, "200 OK", SUCCESS_HTML).await;
            break code.clone();
        };

    let http_client = oauth_http_client()?;

    let token_result = client
        .exchange_code(AuthorizationCode::new(code.clone()))
        .set_pkce_verifier(pkce_verifier)
        .request_async(&http_client)
        .await
        .map_err(|err| {
            UploadError::Auth(redact_secrets(
                &format!("the authorization code was rejected: {err}"),
                &[client_secret.as_deref().unwrap_or_default()],
            ))
        })?;

    let access_token = token_result.access_token().secret().clone();
    let refresh_token = token_result
        .refresh_token()
        .map(|token| token.secret().clone())
        .filter(|token| !token.is_empty());

    secrets
        .set(SecretKey::GDriveAccessToken, &access_token)
        .map_err(|err| UploadError::Secret(err.to_string()))?;
    if let Some(refresh_token) = refresh_token.as_deref() {
        secrets
            .set(SecretKey::GDriveRefreshToken, refresh_token)
            .map_err(|err| UploadError::Secret(err.to_string()))?;
    }

    Ok(OAuthTokenSet {
        access_token,
        refresh_token,
    })
}

/// Exchange the stored refresh token for a fresh access token.
pub async fn refresh_access_token(
    client_id: &str,
    client_secret: Option<&str>,
    endpoints: &OAuthEndpoints,
    secrets: &dyn SecretStore,
) -> Result<String, UploadError> {
    let client_id = client_id.trim();
    if client_id.is_empty() {
        return Err(UploadError::Config(
            "the OAuth Client ID is missing".to_string(),
        ));
    }

    let refresh_token = secrets
        .get(SecretKey::GDriveRefreshToken)
        .map_err(|err| UploadError::Secret(err.to_string()))?
        .filter(|token| !token.trim().is_empty())
        .ok_or_else(|| {
            UploadError::Auth("Google Drive is not connected; authorize it first".to_string())
        })?;

    let client_secret = resolve_client_secret(client_secret, secrets)?;

    let client = BasicClient::new(ClientId::new(client_id.to_string()))
        .set_token_uri(parse_token_url(&endpoints.token_url)?);
    let client = match client_secret.as_deref() {
        Some(secret) => client.set_client_secret(ClientSecret::new(secret.to_string())),
        None => client,
    };

    let http_client = oauth_http_client()?;

    let token_result = client
        .exchange_refresh_token(&RefreshToken::new(refresh_token.clone()))
        .request_async(&http_client)
        .await
        .map_err(|err| {
            UploadError::Auth(redact_secrets(
                &format!("the access token could not be refreshed: {err}"),
                &[
                    refresh_token.as_str(),
                    client_secret.as_deref().unwrap_or_default(),
                ],
            ))
        })?;

    let access_token = token_result.access_token().secret().clone();
    secrets
        .set(SecretKey::GDriveAccessToken, &access_token)
        .map_err(|err| UploadError::Secret(err.to_string()))?;

    if let Some(rotated) = token_result
        .refresh_token()
        .map(|token| token.secret().clone())
        .filter(|token| !token.is_empty())
    {
        secrets
            .set(SecretKey::GDriveRefreshToken, &rotated)
            .map_err(|err| UploadError::Secret(err.to_string()))?;
    }

    Ok(access_token)
}

/// Remove the stored Google Drive tokens, keeping the client secret.
pub fn disconnect_google_drive(secrets: &dyn SecretStore) -> Result<(), UploadError> {
    secrets
        .delete(SecretKey::GDriveAccessToken)
        .map_err(|err| UploadError::Secret(err.to_string()))?;
    secrets
        .delete(SecretKey::GDriveRefreshToken)
        .map_err(|err| UploadError::Secret(err.to_string()))?;
    Ok(())
}

/// Whether either Google Drive token is stored.
pub fn has_gdrive_tokens(secrets: &dyn SecretStore) -> Result<bool, SecretError> {
    let access = secrets.get(SecretKey::GDriveAccessToken)?;
    let refresh = secrets.get(SecretKey::GDriveRefreshToken)?;

    Ok(access.is_some_and(|token| !token.trim().is_empty())
        || refresh.is_some_and(|token| !token.trim().is_empty()))
}

/// Build the HTTP client used for OAuth token requests.
fn oauth_http_client() -> Result<oauth2::reqwest::Client, UploadError> {
    oauth2::reqwest::ClientBuilder::new()
        .redirect(oauth2::reqwest::redirect::Policy::none())
        .connect_timeout(OAUTH_CONNECT_TIMEOUT)
        .timeout(OAUTH_REQUEST_TIMEOUT)
        .build()
        .map_err(|err| UploadError::Transport(format!("the HTTP client failed: {err}")))
}

fn resolve_client_secret(
    client_secret: Option<&str>,
    secrets: &dyn SecretStore,
) -> Result<Option<String>, UploadError> {
    if let Some(secret) = client_secret
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return Ok(Some(secret.to_string()));
    }

    let stored = secrets
        .get(SecretKey::GDriveClientSecret)
        .map_err(|err| UploadError::Secret(err.to_string()))?;

    Ok(stored
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty()))
}

fn parse_auth_url(url: &str) -> Result<AuthUrl, UploadError> {
    AuthUrl::new(url.to_string())
        .map_err(|err| UploadError::Config(format!("the Google auth URL is invalid: {err}")))
}

fn parse_token_url(url: &str) -> Result<TokenUrl, UploadError> {
    TokenUrl::new(url.to_string())
        .map_err(|err| UploadError::Config(format!("the Google token URL is invalid: {err}")))
}

fn parse_redirect_url(url: &str) -> Result<RedirectUrl, UploadError> {
    RedirectUrl::new(url.to_string())
        .map_err(|err| UploadError::Config(format!("the OAuth redirect URL is invalid: {err}")))
}

async fn read_callback_request(stream: &mut TcpStream) -> std::io::Result<String> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") || buffer.len() >= 64 * 1024 {
            break;
        }
    }

    Ok(String::from_utf8_lossy(&buffer).into_owned())
}

fn callback_parameters(request: &str) -> HashMap<String, String> {
    let Some(target) = request
        .lines()
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
    else {
        return HashMap::new();
    };

    let Ok(base) = url::Url::parse("http://127.0.0.1") else {
        return HashMap::new();
    };

    base.join(target)
        .map(|url| url.query_pairs().into_owned().collect())
        .unwrap_or_default()
}

async fn write_callback_response(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.flush().await;
}

#[cfg(test)]
#[path = "gdrive_auth_tests.rs"]
mod tests;
