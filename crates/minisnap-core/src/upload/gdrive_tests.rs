use super::*;
use crate::config::MemorySecretStore;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;

fn no_progress(_sent: u64, _total: u64) {}

#[derive(Clone)]
struct RecordedRequest {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl RecordedRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn body_text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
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
    let mut parts = request_line.split_whitespace();
    let method = parts.next().expect("the method is present").to_string();
    let target = parts.next().expect("the target is present").to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| {
            let (key, value) = line.split_once(':')?;
            Some((key.trim().to_string(), value.trim().to_string()))
        })
        .collect();
    let content_length = headers
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);

    while buffer.len() < header_end + content_length {
        let read = stream.read(&mut chunk).expect("the body is readable");
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);
    }

    let body_end = (header_end + content_length).min(buffer.len());
    RecordedRequest {
        method,
        target,
        headers,
        body: buffer[header_end..body_end].to_vec(),
    }
}

fn start_server(responses: Vec<(u16, String)>) -> MockServer {
    let listener = TcpListener::bind("127.0.0.1:0").expect("the mock server binds");
    let address = listener
        .local_addr()
        .expect("the mock server has an address");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let recorded = Arc::clone(&requests);

    std::thread::spawn(move || {
        for (status, body) in responses {
            let Ok((mut stream, _)) = listener.accept() else {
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

fn config_with_folder(folder_id: &str) -> GDriveConfig {
    GDriveConfig {
        client_id: "client.apps.googleusercontent.com".to_string(),
        folder_id: folder_id.to_string(),
        public_by_default: false,
    }
}

fn secrets_with_access(token: &str) -> Arc<MemorySecretStore> {
    let secrets = Arc::new(MemorySecretStore::new());
    secrets
        .set(SecretKey::GDriveAccessToken, token)
        .expect("the access token is stored");
    secrets
}

fn uploaded_json() -> String {
    r#"{"id":"file-123","webViewLink":"https://drive.google.com/file/d/file-123/view"}"#.to_string()
}

#[tokio::test]
async fn test_upload_private_folder_sends_multipart_and_skips_permissions() {
    let server = start_server(vec![(200, uploaded_json())]);
    let secrets = secrets_with_access("access-token");
    let uploader = GoogleDriveUploader::with_endpoints(
        config_with_folder("folder-abc"),
        secrets,
        server.base_url.clone(),
        server.base_url.clone(),
        OAuthEndpoints::default(),
    );

    let png_bytes = b"\x89PNG\r\n\x1a\npayload-bytes";
    let result = uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(png_bytes),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect("the private upload succeeds");

    assert_eq!(
        result,
        UploadResult {
            url: "https://drive.google.com/file/d/file-123/view".to_string(),
            warning: None,
        }
    );

    let requests = server.requests();
    assert_eq!(requests.len(), 1, "a private upload skips permissions");
    let request = &requests[0];
    assert_eq!(request.method, "POST");
    assert!(
        request
            .target
            .starts_with("/upload/drive/v3/files?uploadType=multipart"),
        "unexpected upload target {}",
        request.target
    );
    let content_type = request
        .header("content-type")
        .expect("the upload declares a content type");
    assert!(
        content_type.starts_with("multipart/related; boundary="),
        "unexpected content type {content_type}"
    );
    assert_eq!(request.header("authorization"), Some("Bearer access-token"));

    let body = request.body_text();
    assert!(body.contains("\"name\":\"shot.png\""), "{body}");
    assert!(body.contains("\"parents\":[\"folder-abc\"]"), "{body}");
    assert!(body.contains("Content-Type: image/png"), "{body}");
    assert!(
        request
            .body
            .windows(png_bytes.len())
            .any(|window| window == png_bytes),
        "the multipart body must carry the PNG bytes"
    );
    assert!(
        !requests
            .iter()
            .any(|request| request.target.contains("/permissions")),
        "a private upload must not add permissions"
    );
}

#[tokio::test]
async fn test_upload_public_link_creates_anyone_reader_permission() {
    let server = start_server(vec![(200, uploaded_json()), (200, "{}".to_string())]);
    let secrets = secrets_with_access("access-token");
    let uploader = GoogleDriveUploader::with_endpoints(
        config_with_folder("folder-abc"),
        secrets,
        server.base_url.clone(),
        server.base_url.clone(),
        OAuthEndpoints::default(),
    );

    uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(b"png-bytes"),
            &UploadOptions { make_public: true },
            &no_progress,
        )
        .await
        .expect("the public upload succeeds");

    let requests = server.requests();
    assert_eq!(
        requests.len(),
        2,
        "a public upload adds one permission call"
    );
    let permission = &requests[1];
    assert_eq!(permission.method, "POST");
    assert_eq!(permission.target, "/drive/v3/files/file-123/permissions");
    assert_eq!(
        permission.header("authorization"),
        Some("Bearer access-token")
    );
    let body: serde_json::Value =
        serde_json::from_slice(&permission.body).expect("the permission body is JSON");
    assert_eq!(
        body,
        serde_json::json!({"role": "reader", "type": "anyone"})
    );
}

#[tokio::test]
async fn test_upload_root_url_normalization_and_invalid_folder_rejection() {
    let server = start_server(vec![
        (200, r#"{"id":"root-file"}"#.to_string()),
        (200, uploaded_json()),
    ]);
    let secrets = secrets_with_access("access-token");

    let root = GoogleDriveUploader::with_endpoints(
        config_with_folder("   "),
        Arc::clone(&secrets) as Arc<dyn SecretStore>,
        server.base_url.clone(),
        server.base_url.clone(),
        OAuthEndpoints::default(),
    );
    let result = root
        .upload(
            "root.png",
            UploadSource::Bytes(b"png-bytes"),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect("the root upload succeeds");
    assert_eq!(
        result.url, "https://drive.google.com/file/d/root-file/view",
        "a missing webViewLink falls back to the file URL"
    );

    let url_folder = GoogleDriveUploader::with_endpoints(
        config_with_folder("https://drive.google.com/drive/folders/1AbC-d_ef?usp=sharing"),
        Arc::clone(&secrets) as Arc<dyn SecretStore>,
        server.base_url.clone(),
        server.base_url.clone(),
        OAuthEndpoints::default(),
    );
    url_folder
        .upload(
            "url.png",
            UploadSource::Bytes(b"png-bytes"),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect("the pasted folder URL upload succeeds");

    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    let root_body = requests[0].body_text();
    assert!(
        !root_body.contains("parents"),
        "a root upload must omit parents: {root_body}"
    );
    let url_body = requests[1].body_text();
    assert!(
        url_body.contains("\"parents\":[\"1AbC-d_ef\"]"),
        "a pasted URL must resolve to the folder ID: {url_body}"
    );

    let invalid = GoogleDriveUploader::with_endpoints(
        config_with_folder("https://example.com/not-a-folder"),
        secrets,
        server.base_url.clone(),
        server.base_url.clone(),
        OAuthEndpoints::default(),
    );
    let rejected = invalid
        .upload(
            "bad.png",
            UploadSource::Bytes(b"png-bytes"),
            &UploadOptions::default(),
            &no_progress,
        )
        .await;
    assert!(
        matches!(rejected, Err(UploadError::Config(_))),
        "an invalid folder must be a configuration error"
    );
    assert_eq!(
        server.requests().len(),
        2,
        "an invalid folder must not reach the network"
    );
}

#[tokio::test]
async fn test_upload_permission_failure_returns_url_with_redacted_warning() {
    let server = start_server(vec![
        (200, uploaded_json()),
        (403, "denied for access-token".to_string()),
    ]);
    let secrets = secrets_with_access("access-token");
    let uploader = GoogleDriveUploader::with_endpoints(
        config_with_folder("folder-abc"),
        secrets,
        server.base_url.clone(),
        server.base_url.clone(),
        OAuthEndpoints::default(),
    );

    let result = uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(b"png-bytes"),
            &UploadOptions { make_public: true },
            &no_progress,
        )
        .await
        .expect("a failed permission must not fail the whole upload");

    assert_eq!(
        result.url, "https://drive.google.com/file/d/file-123/view",
        "the upload URL must survive the permission failure"
    );
    let warning = result
        .warning
        .expect("the failure is reported as a warning");
    assert!(
        warning.contains("public link permission failed"),
        "unexpected warning {warning}"
    );
    assert!(
        !warning.contains("Uploaded"),
        "the warning must not repeat the upload status: {warning}"
    );
    assert!(
        !warning.contains("access-token"),
        "the warning must not leak the access token: {warning}"
    );
    assert_eq!(
        server.requests().len(),
        2,
        "the permission request is still attempted"
    );
}

#[tokio::test]
async fn test_upload_public_link_without_file_id_returns_warning_without_permission_call() {
    let server = start_server(vec![(
        200,
        r#"{"webViewLink":"https://drive.google.com/file/d/missing-id/view"}"#.to_string(),
    )]);
    let secrets = secrets_with_access("access-token");
    let uploader = GoogleDriveUploader::with_endpoints(
        config_with_folder("folder-abc"),
        secrets,
        server.base_url.clone(),
        server.base_url.clone(),
        OAuthEndpoints::default(),
    );

    let result = uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(b"png-bytes"),
            &UploadOptions { make_public: true },
            &no_progress,
        )
        .await
        .expect("a missing file ID must not fail the upload");

    assert_eq!(
        result.url,
        "https://drive.google.com/file/d/missing-id/view"
    );
    let warning = result
        .warning
        .expect("the missing file ID is reported as a warning");
    assert!(
        warning.contains("file ID was missing"),
        "unexpected warning {warning}"
    );
    assert_eq!(
        server.requests().len(),
        1,
        "without a file ID the permissions endpoint must not be called"
    );
}

#[tokio::test]
async fn test_upload_refreshes_once_on_unauthorized_and_retries() {
    let server = start_server(vec![(401, "{}".to_string()), (200, uploaded_json())]);
    let token_server = start_server(vec![(
            200,
            r#"{"access_token":"fresh-token","token_type":"Bearer","expires_in":3600,"refresh_token":"refresh-token"}"#
                .to_string(),
        )]);
    let secrets = Arc::new(MemorySecretStore::new());
    secrets
        .set(SecretKey::GDriveAccessToken, "stale-token")
        .expect("the stale token is stored");
    secrets
        .set(SecretKey::GDriveRefreshToken, "refresh-token")
        .expect("the refresh token is stored");

    let uploader = GoogleDriveUploader::with_endpoints(
        config_with_folder("folder-abc"),
        Arc::clone(&secrets) as Arc<dyn SecretStore>,
        server.base_url.clone(),
        server.base_url.clone(),
        OAuthEndpoints {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".to_string(),
            token_url: format!("{}/token", token_server.base_url),
        },
    );

    uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(b"png-bytes"),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect("the retried upload succeeds");

    let requests = server.requests();
    assert_eq!(requests.len(), 2, "a 401 triggers exactly one retry");
    assert_eq!(
        requests[0].header("authorization"),
        Some("Bearer stale-token")
    );
    assert_eq!(
        requests[1].header("authorization"),
        Some("Bearer fresh-token"),
        "the retry must use the refreshed token"
    );
    assert_eq!(
        token_server.requests().len(),
        1,
        "the access token must be refreshed exactly once"
    );
    assert_eq!(
        secrets
            .get(SecretKey::GDriveAccessToken)
            .expect("the access token reads"),
        Some("fresh-token".to_string())
    );
}

#[tokio::test]
async fn test_upload_redacts_tokens_and_client_secret_in_errors() {
    let server = start_server(vec![
        (401, "{}".to_string()),
        (
            500,
            "server rejected stale-access-token fresh-token refresh-token client-secret"
                .to_string(),
        ),
    ]);
    let token_server = start_server(vec![(
            200,
            r#"{"access_token":"fresh-token","token_type":"Bearer","expires_in":3600,"refresh_token":"refresh-token"}"#
                .to_string(),
        )]);
    let secrets = Arc::new(MemorySecretStore::new());
    secrets
        .set(SecretKey::GDriveAccessToken, "stale-access-token")
        .expect("the stale token is stored");
    secrets
        .set(SecretKey::GDriveRefreshToken, "refresh-token")
        .expect("the refresh token is stored");
    secrets
        .set(SecretKey::GDriveClientSecret, "client-secret")
        .expect("the client secret is stored");

    let uploader = GoogleDriveUploader::with_endpoints(
        config_with_folder("folder-abc"),
        secrets,
        server.base_url.clone(),
        server.base_url.clone(),
        OAuthEndpoints {
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".to_string(),
            token_url: format!("{}/token", token_server.base_url),
        },
    );

    let error = uploader
        .upload(
            "shot.png",
            UploadSource::Bytes(b"png-bytes"),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect_err("the rejected retry must fail");
    let message = error.to_string();

    for secret in [
        "stale-access-token",
        "fresh-token",
        "refresh-token",
        "client-secret",
    ] {
        assert!(
            !message.contains(secret),
            "the error must not leak `{secret}`: {message}"
        );
    }
}

#[tokio::test]
async fn test_drive_file_source_returns_error() {
    let secrets = Arc::new(MemorySecretStore::new());
    let uploader = GoogleDriveUploader::new(GDriveConfig::default(), secrets);
    let path = std::env::temp_dir().join(format!(
        "minisnap-drive-file-source-{}.mp4",
        std::process::id()
    ));
    std::fs::write(&path, b"movie-bytes").expect("the source file is written");

    let error = uploader
        .upload(
            "clip.mp4",
            UploadSource::File(&path),
            &UploadOptions::default(),
            &no_progress,
        )
        .await
        .expect_err("Drive accepts encoded images only");

    assert!(
        matches!(error, UploadError::UnsupportedSource(_)),
        "a file source must be a typed error: {error:?}"
    );
    let _ = std::fs::remove_file(&path);
}
