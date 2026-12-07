use std::time::Duration;

use crate::update::UpdateError;

/// Build the HTTP client every update request uses.
pub(crate) fn client(timeout: Duration) -> Result<reqwest::Client, UpdateError> {
    reqwest::ClientBuilder::new()
        .timeout(timeout)
        .build()
        .map_err(|err| UpdateError::Transport(format!("the HTTP client failed: {err}")))
}

/// Map a request failure to a timeout or a transport error.
pub(crate) fn error(err: reqwest::Error, context: &str) -> UpdateError {
    if err.is_timeout() {
        UpdateError::Timeout
    } else {
        UpdateError::Transport(format!("{context}: {err}"))
    }
}

/// Reject a response that is not a successful HTTP status.
pub(crate) fn check_status(response: &reqwest::Response) -> Result<(), UpdateError> {
    if response.status().is_success() {
        Ok(())
    } else {
        Err(UpdateError::HttpStatus(response.status().as_u16()))
    }
}
