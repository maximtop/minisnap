use std::future::Future;
use std::time::Duration;

use serde::Deserialize;

use crate::config::UpdateChannel;
use crate::update::UpdateError;
use crate::update::version::AppVersion;

/// How many releases one feed request asks for.
pub const RELEASES_PER_PAGE: usize = 30;

/// Longest a feed request may take.
pub const FEED_TIMEOUT: Duration = Duration::from_secs(30);

/// GitHub requires a non-empty user agent.
const UPDATE_USER_AGENT: &str = "minisnap-updater";

/// The Accept header selects the release feed's response media type.
const GITHUB_ACCEPT: &str = "application/vnd.github+json";

/// Suffix of the release asset the updater downloads.
const ZIP_SUFFIX: &str = ".zip";

/// One asset attached to a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    /// Download URL.
    pub url: String,
    /// `sha256:<hex>` digest, when GitHub provides one.
    pub digest: Option<String>,
}

/// One installable release selected from the feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Parsed release version.
    pub version: AppVersion,
    /// The `.zip` asset that holds the app.
    pub asset: ReleaseAsset,
}

/// One release as it arrives from the GitHub API.
#[derive(Debug, Clone, Deserialize)]
pub struct FeedRelease {
    /// Release tag, such as `v0.1.0` or `v0.1.0-nightly.20261204.1`.
    pub tag_name: String,
    /// Whether the release is still a draft.
    #[serde(default)]
    pub draft: bool,
    /// Whether the release is marked as a prerelease.
    #[serde(default)]
    pub prerelease: bool,
    /// Assets attached to the release.
    #[serde(default)]
    pub assets: Vec<FeedAsset>,
}

/// One asset as it arrives from the GitHub API.
#[derive(Debug, Clone, Deserialize)]
pub struct FeedAsset {
    /// File name.
    pub name: String,
    /// Download URL.
    pub browser_download_url: String,
    /// `sha256:<hex>` digest, when present.
    #[serde(default)]
    pub digest: Option<String>,
}

/// Source of newer releases.
pub trait ReleaseFeed: Send + Sync {
    /// Find the newest release newer than `current` for `channel`.
    fn latest(
        &self,
        channel: UpdateChannel,
        current: &AppVersion,
    ) -> impl Future<Output = Result<Option<Release>, UpdateError>> + Send;
}

/// Release feed backed by the GitHub Releases API.
pub struct GitHubReleaseFeed {
    url: String,
    timeout: Duration,
}

impl GitHubReleaseFeed {
    /// Build a feed client for a releases endpoint.
    pub fn new(url: String) -> Self {
        Self {
            url,
            timeout: FEED_TIMEOUT,
        }
    }

    /// Build a feed client with a custom request timeout for tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn with_timeout(url: String, timeout: Duration) -> Self {
        Self { url, timeout }
    }
}

impl ReleaseFeed for GitHubReleaseFeed {
    fn latest(
        &self,
        channel: UpdateChannel,
        current: &AppVersion,
    ) -> impl Future<Output = Result<Option<Release>, UpdateError>> + Send {
        let url = self.url.clone();
        let timeout = self.timeout;
        let current = *current;

        async move {
            let client = crate::update::http::client(timeout)?;

            let response = client
                .get(&url)
                .query(&[("per_page", RELEASES_PER_PAGE)])
                .header(reqwest::header::USER_AGENT, UPDATE_USER_AGENT)
                .header(reqwest::header::ACCEPT, GITHUB_ACCEPT)
                .send()
                .await
                .map_err(|err| crate::update::http::error(err, "the release feed failed"))?;

            crate::update::http::check_status(&response)?;

            let releases: Vec<FeedRelease> = response.json().await.map_err(|err| {
                if err.is_timeout() {
                    UpdateError::Timeout
                } else {
                    UpdateError::InvalidFeed(err.to_string())
                }
            })?;

            Ok(select_release(&releases, channel, &current))
        }
    }
}

/// Pick the highest eligible release from a feed page.
///
/// Drafts, unparsable tags, releases without a `.zip`, and versions at or
/// below `current` are skipped. Stable accepts only non-prerelease tags;
/// Nightly accepts both. Feed order does not matter.
pub fn select_release(
    releases: &[FeedRelease],
    channel: UpdateChannel,
    current: &AppVersion,
) -> Option<Release> {
    let mut selected: Option<Release> = None;

    for release in releases {
        if release.draft {
            continue;
        }
        let Ok(version) = AppVersion::parse(&release.tag_name) else {
            continue;
        };
        if channel == UpdateChannel::Stable && (release.prerelease || version.is_nightly()) {
            continue;
        }
        if version <= *current {
            continue;
        }

        let Some(asset) = release
            .assets
            .iter()
            .find(|asset| asset.name.to_lowercase().ends_with(ZIP_SUFFIX))
        else {
            continue;
        };

        if selected
            .as_ref()
            .is_some_and(|existing| existing.version >= version)
        {
            continue;
        }

        selected = Some(Release {
            version,
            asset: ReleaseAsset {
                url: asset.browser_download_url.clone(),
                digest: asset.digest.clone(),
            },
        });
    }

    selected
}

#[cfg(test)]
#[path = "feed_tests.rs"]
mod tests;
