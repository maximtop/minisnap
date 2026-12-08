use image::{Rgba, RgbaImage};
use minisnap_core::config::{AppConfig, MemorySecretStore, UpdateChannel, UploadDestination};
use minisnap_core::document::ImageDocument;
use minisnap_core::upload::HostKeyStatus;

use super::WindowContent;
use super::surface::{WindowRedrawAction, draw_content};
use crate::editor_state::EditorState;
use crate::onboarding_state::{OnboardingScreen, OnboardingWindowState};
use crate::prefs_state::{HostKeyPromptState, PrefsState};

pub(super) fn editor_state(width: u32, height: u32) -> EditorState {
    let image = RgbaImage::from_pixel(width, height, Rgba([5, 10, 15, 255]));
    EditorState::new(ImageDocument::new(image), Default::default())
}

pub(super) fn prefs_state() -> PrefsState {
    PrefsState::from_config_and_secrets(
        &AppConfig::default(),
        &MemorySecretStore::new(),
        Vec::new(),
        None,
        UpdateChannel::Stable,
    )
}

/// Draw one frame of a window's content and report its action.
pub(super) fn run_window_frame(
    ctx: &egui::Context,
    content: &mut WindowContent,
    events: Vec<egui::Event>,
) -> WindowRedrawAction {
    crate::test_support::run_frame(ctx, events, |ctx| {
        draw_content(
            ctx,
            content,
            &crate::document_texture::EditorTextures::placeholder(egui::TextureId::Managed(0)),
            2.0,
            UploadDestination::Sftp,
            None,
            &[],
        )
    })
}

pub(super) fn host_key_prompt() -> HostKeyPromptState {
    let (reply, _receiver) = tokio::sync::oneshot::channel();
    HostKeyPromptState::new(HostKeyStatus::Matched, reply)
}

pub(super) fn onboarding_window_state() -> OnboardingWindowState {
    OnboardingWindowState::new(OnboardingScreen::Intro, "⌥⌘5".to_string())
}

pub(super) fn content_name(content: &WindowContent) -> &'static str {
    match content {
        WindowContent::Editor(_) => "editor",
        WindowContent::Preferences(_) => "preferences",
        WindowContent::HostKeyPrompt(_) => "host key prompt",
        WindowContent::Onboarding(_) => "onboarding",
        WindowContent::Selection(_) => "selection",
        WindowContent::RecordingPanel(_) => "recording panel",
        WindowContent::Clip(_) => "clip",
    }
}

pub(super) fn command_modifiers() -> egui::Modifiers {
    egui::Modifiers {
        mac_cmd: true,
        command: true,
        ..Default::default()
    }
}

pub(super) fn command_shift_modifiers() -> egui::Modifiers {
    egui::Modifiers {
        shift: true,
        ..command_modifiers()
    }
}
