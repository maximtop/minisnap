pub mod capture;
pub mod clipboard;
/// Runs external commands through one testable runner.
pub mod command;
pub mod config;
mod diagnostic;
pub mod document;
/// Pixel effects applied to screenshot pixels: blur and spotlight dimming.
pub mod effects;
pub mod filename;
/// Playback, thumbnails, and export of recordings.
pub mod media;
pub mod notify;
/// Supervises the system recording process.
pub mod recording;
pub mod render;
/// Premultiplied Lanczos3 resampling shared by the document and the composition.
mod resample;
/// Version rules, bundle identity, release feed, and verified install.
pub mod update;
pub mod upload;
