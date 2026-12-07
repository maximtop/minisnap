use std::borrow::Cow;
#[cfg(any(test, feature = "test-util"))]
use std::sync::{Mutex, MutexGuard};

use image::RgbaImage;

/// Reasons the system clipboard could not be used.
#[derive(Debug, thiserror::Error)]
pub enum ClipboardError {
    #[error("clipboard backend error: {0}")]
    Backend(String),
    #[error("clipboard image could not be converted: {0}")]
    InvalidImage(String),
}

/// Read images from and write images or URLs to the system clipboard.
pub trait ClipboardBackend: Send + Sync {
    fn read_image(&self) -> Result<Option<RgbaImage>, ClipboardError>;
    fn write_image(&self, image: &RgbaImage) -> Result<(), ClipboardError>;
    fn write_text(&self, text: &str) -> Result<(), ClipboardError>;
}

/// macOS pasteboard backed clipboard.
pub struct ArboardClipboard;

impl ArboardClipboard {
    /// Build a backend over the system pasteboard.
    pub fn new() -> Self {
        Self
    }

    fn clipboard() -> Result<arboard::Clipboard, ClipboardError> {
        arboard::Clipboard::new().map_err(|err| ClipboardError::Backend(err.to_string()))
    }
}

impl Default for ArboardClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipboardBackend for ArboardClipboard {
    fn read_image(&self) -> Result<Option<RgbaImage>, ClipboardError> {
        match Self::clipboard()?.get_image() {
            Ok(data) => {
                let arboard::ImageData {
                    width,
                    height,
                    bytes,
                } = data;
                let width = width as u32;
                let height = height as u32;
                RgbaImage::from_raw(width, height, bytes.into_owned())
                    .map(Some)
                    .ok_or_else(|| {
                        ClipboardError::InvalidImage(format!(
                            "a {width}x{height} buffer does not match the RGBA layout"
                        ))
                    })
            }
            Err(arboard::Error::ContentNotAvailable) => Ok(None),
            Err(err) => Err(ClipboardError::Backend(err.to_string())),
        }
    }

    fn write_image(&self, image: &RgbaImage) -> Result<(), ClipboardError> {
        let data = arboard::ImageData {
            width: image.width() as usize,
            height: image.height() as usize,
            bytes: Cow::Owned(image.as_raw().clone()),
        };
        Self::clipboard()?
            .set_image(data)
            .map_err(|err| ClipboardError::Backend(err.to_string()))
    }

    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        Self::clipboard()?
            .set_text(text.to_string())
            .map_err(|err| ClipboardError::Backend(err.to_string()))
    }
}

#[cfg(any(test, feature = "test-util"))]
#[derive(Default)]
struct MockState {
    image: Option<RgbaImage>,
    text: Option<String>,
}

/// In-memory clipboard for tests.
#[cfg(any(test, feature = "test-util"))]
pub struct MockClipboard {
    state: Mutex<MockState>,
}

#[cfg(any(test, feature = "test-util"))]
impl MockClipboard {
    /// Create an empty clipboard for tests.
    pub fn new() -> Self {
        Self {
            state: Mutex::new(MockState::default()),
        }
    }

    /// Most recent text written through the backend, if any.
    pub fn last_text(&self) -> Option<String> {
        self.state().text.clone()
    }

    /// Replace the stored image without going through the backend.
    pub fn set_image(&self, image: Option<RgbaImage>) {
        self.state().image = image;
    }

    fn state(&self) -> MutexGuard<'_, MockState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(any(test, feature = "test-util"))]
impl Default for MockClipboard {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(test, feature = "test-util"))]
impl ClipboardBackend for MockClipboard {
    fn read_image(&self) -> Result<Option<RgbaImage>, ClipboardError> {
        Ok(self.state().image.clone())
    }

    fn write_image(&self, image: &RgbaImage) -> Result<(), ClipboardError> {
        self.state().image = Some(image.clone());
        Ok(())
    }

    fn write_text(&self, text: &str) -> Result<(), ClipboardError> {
        self.state().text = Some(text.to_string());
        Ok(())
    }
}

#[cfg(test)]
#[path = "clipboard_tests.rs"]
mod tests;
