use std::sync::Arc;
use std::time::Duration;

use crate::config::{GDriveConfig, SecretKey, SecretStore, parse_drive_folder_id};
use crate::upload::UploadError;
use crate::upload::UploadOptions;
use crate::upload::UploadResult;
use crate::upload::UploadSource;
use crate::upload::Uploader;
use crate::upload::gdrive_auth::{
    OAuthEndpoints, authorize_loopback, disconnect_google_drive, refresh_access_token,
};
use crate::upload::is_plain_filename;

/// Base URL for the Drive upload endpoint.
pub const GOOGLE_UPLOAD_BASE_URL: &str = "https://www.googleapis.com";
/// Base URL for the Drive REST API.
pub const GOOGLE_API_BASE_URL: &str = "https://www.googleapis.com";
/// Timeout applied to one Drive HTTP request.
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(30);

const UPLOAD_FIELDS: &str = "id,webViewLink";
const PNG_CONTENT_TYPE: &str = "image/png";

/// Uploads PNG files to Google Drive with OAuth 2.0 PKCE.
pub struct GoogleDriveUploader {
    config: GDriveConfig,
    secrets: Arc<dyn SecretStore>,
    upload_base_url: String,
    api_base_url: String,
    oauth_endpoints: OAuthEndpoints,
}

impl GoogleDriveUploader {
    pub fn new(config: GDriveConfig, secrets: Arc<dyn SecretStore>) -> Self {
        Self::with_endpoints(
            config,
            secrets,
            GOOGLE_UPLOAD_BASE_URL.to_string(),
            GOOGLE_API_BASE_URL.to_string(),
            OAuthEndpoints::default(),
        )
    }

    pub fn with_endpoints(
        config: GDriveConfig,
        secrets: Arc<dyn SecretStore>,
        upload_base_url: String,
        api_base_url: String,
        oauth_endpoints: OAuthEndpoints,
    ) -> Self {
        Self {
            config,
            secrets,
            upload_base_url,
            api_base_url,
            oauth_endpoints,
        }
    }

    /// Run the OAuth loopback flow with an optional transient client secret.
    pub async fn authorize(
        &self,
        client_secret_override: Option<String>,
    ) -> Result<(), UploadError> {
        authorize_loopback(
            &self.config.client_id,
            client_secret_override.as_deref(),
            self.secrets.as_ref(),
        )
        .await
        .map(|_| ())
    }

    /// Remove the stored Google Drive tokens.
    pub fn disconnect(&self) -> Result<(), UploadError> {
        disconnect_google_drive(self.secrets.as_ref())
    }

    async fn run_upload(
        &self,
        filename: &str,
        bytes: &[u8],
        opts: &UploadOptions,
    ) -> Result<UploadResult, UploadError> {
        if !is_plain_filename(filename) {
            return Err(UploadError::Config(format!(
                "`{filename}` is not a plain filename"
            )));
        }
        if self.config.client_id.trim().is_empty() {
            return Err(UploadError::Config(
                "the OAuth Client ID is missing".to_string(),
            ));
        }

        let folder_id = self.folder_id()?;
        let mut access_token = self.access_token().await?;

        let boundary = format!("minisnap-{:016x}", rand::random::<u64>());
        let payload = multipart_payload(&boundary, filename, folder_id.as_deref(), bytes);
        let upload_url = format!(
            "{}/upload/drive/v3/files?uploadType=multipart&fields={UPLOAD_FIELDS}",
            self.upload_base_url.trim_end_matches('/')
        );

        let client = http_client()?;
        let mut response =
            send_upload(&client, &upload_url, &boundary, &access_token, &payload).await?;

        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            access_token = self.refresh().await?;
            response =
                send_upload(&client, &upload_url, &boundary, &access_token, &payload).await?;
        }

        let status = response.status();
        let body = response
            .text()
            .await
            .map_err(|err| UploadError::Transport(format!("the Drive response failed: {err}")))?;

        if !status.is_success() {
            return Err(UploadError::Transport(format!(
                "Google Drive rejected the upload with {status}: {body}"
            )));
        }

        let metadata: serde_json::Value = serde_json::from_str(&body).map_err(|err| {
            UploadError::Transport(format!("the Drive response could not be parsed: {err}"))
        })?;
        let id = metadata
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_string();
        let web_view_link = metadata
            .get("webViewLink")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();

        if id.is_empty() && web_view_link.is_empty() {
            return Err(UploadError::Transport(
                "Google Drive did not return the uploaded file".to_string(),
            ));
        }

        let url = if web_view_link.is_empty() {
            format!("https://drive.google.com/file/d/{id}/view")
        } else {
            web_view_link.to_string()
        };

        let warning = if !opts.make_public {
            None
        } else if id.is_empty() {
            Some(
                "public link access could not be enabled because the file ID was missing"
                    .to_string(),
            )
        } else {
            match self.make_public(&client, &id, &mut access_token).await {
                Ok(()) => None,
                Err(err) => {
                    let redacted = err.with_redacted_secrets(&self.redaction_list());
                    Some(format!(
                        "public link permission failed: {}",
                        redacted.to_string().trim()
                    ))
                }
            }
        };

        Ok(UploadResult { url, warning })
    }

    async fn make_public(
        &self,
        client: &reqwest::Client,
        file_id: &str,
        access_token: &mut String,
    ) -> Result<(), UploadError> {
        let permission_url = format!(
            "{}/drive/v3/files/{file_id}/permissions",
            self.api_base_url.trim_end_matches('/')
        );
        let body = serde_json::json!({"role": "reader", "type": "anyone"});

        let mut response = send_permission(client, &permission_url, access_token, &body).await?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            *access_token = self.refresh().await?;
            response = send_permission(client, &permission_url, access_token, &body).await?;
        }

        let status = response.status();
        if status.is_success() {
            return Ok(());
        }

        let body = response
            .text()
            .await
            .map_err(|err| UploadError::Transport(format!("the Drive response failed: {err}")))?;
        Err(UploadError::Transport(format!(
            "Google Drive rejected the public permission with {status}: {body}"
        )))
    }

    fn folder_id(&self) -> Result<Option<String>, UploadError> {
        let trimmed = self.config.folder_id.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }

        parse_drive_folder_id(trimmed).map(Some).ok_or_else(|| {
            UploadError::Config(format!(
                "`{trimmed}` is not a Google Drive folder ID or URL"
            ))
        })
    }

    async fn access_token(&self) -> Result<String, UploadError> {
        let stored = self
            .secrets
            .get(SecretKey::GDriveAccessToken)
            .map_err(|err| UploadError::Secret(err.to_string()))?
            .filter(|token| !token.trim().is_empty());

        match stored {
            Some(token) => Ok(token),
            None => self.refresh().await,
        }
    }

    async fn refresh(&self) -> Result<String, UploadError> {
        refresh_access_token(
            &self.config.client_id,
            None,
            &self.oauth_endpoints,
            self.secrets.as_ref(),
        )
        .await
    }

    fn redaction_list(&self) -> Vec<String> {
        let mut values = Vec::new();
        for key in [
            SecretKey::GDriveAccessToken,
            SecretKey::GDriveRefreshToken,
            SecretKey::GDriveClientSecret,
        ] {
            if let Ok(Some(value)) = self.secrets.get(key)
                && !value.trim().is_empty()
            {
                values.push(value);
            }
        }
        values
    }
}

#[async_trait::async_trait]
impl Uploader for GoogleDriveUploader {
    async fn upload(
        &self,
        filename: &str,
        source: UploadSource<'_>,
        opts: &UploadOptions,
        _progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<UploadResult, UploadError> {
        let bytes = match source {
            UploadSource::Bytes(bytes) => bytes,
            // Drive needs a resumable upload for video, so video goes to SFTP
            // only, in builds with and without the feature.
            UploadSource::File(_) => {
                return Err(UploadError::UnsupportedSource(
                    "Google Drive can upload images only; video goes to SFTP".to_string(),
                ));
            }
        };
        let mut redactions = self.redaction_list();
        match self.run_upload(filename, bytes, opts).await {
            Ok(result) => Ok(result),
            Err(err) => {
                for value in self.redaction_list() {
                    if !redactions.contains(&value) {
                        redactions.push(value);
                    }
                }
                Err(err.with_redacted_secrets(&redactions))
            }
        }
    }
}

fn http_client() -> Result<reqwest::Client, UploadError> {
    reqwest::ClientBuilder::new()
        .timeout(HTTP_TIMEOUT)
        .build()
        .map_err(|err| UploadError::Transport(format!("the HTTP client failed: {err}")))
}

async fn send_upload(
    client: &reqwest::Client,
    upload_url: &str,
    boundary: &str,
    access_token: &str,
    payload: &[u8],
) -> Result<reqwest::Response, UploadError> {
    client
        .post(upload_url)
        .header(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {access_token}"),
        )
        .header(
            reqwest::header::CONTENT_TYPE,
            format!("multipart/related; boundary={boundary}"),
        )
        .body(payload.to_vec())
        .send()
        .await
        .map_err(|err| UploadError::Transport(format!("the Drive upload failed: {err}")))
}

async fn send_permission(
    client: &reqwest::Client,
    permission_url: &str,
    access_token: &str,
    body: &serde_json::Value,
) -> Result<reqwest::Response, UploadError> {
    client
        .post(permission_url)
        .header(
            reqwest::header::AUTHORIZATION,
            format!("Bearer {access_token}"),
        )
        .json(body)
        .send()
        .await
        .map_err(|err| UploadError::Transport(format!("the permission request failed: {err}")))
}

fn multipart_payload(
    boundary: &str,
    filename: &str,
    folder_id: Option<&str>,
    bytes: &[u8],
) -> Vec<u8> {
    let metadata = match folder_id {
        Some(folder_id) => serde_json::json!({"name": filename, "parents": [folder_id]}),
        None => serde_json::json!({"name": filename}),
    };

    let mut payload = Vec::new();
    payload.extend_from_slice(
        format!("--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n").as_bytes(),
    );
    payload.extend_from_slice(
        &serde_json::to_vec(&metadata).expect("the multipart metadata always serializes"),
    );
    payload.extend_from_slice(
        format!("\r\n--{boundary}\r\nContent-Type: {PNG_CONTENT_TYPE}\r\n\r\n").as_bytes(),
    );
    payload.extend_from_slice(bytes);
    payload.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    payload
}

#[cfg(test)]
#[path = "gdrive_tests.rs"]
mod tests;
