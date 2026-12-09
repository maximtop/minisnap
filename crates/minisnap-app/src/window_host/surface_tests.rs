use minisnap_core::upload::{HostKeyDecision, HostKeyStatus};
use tokio::sync::oneshot::error::TryRecvError;

use super::super::test_helpers::{
    command_modifiers, command_shift_modifiers, content_name, editor_state, host_key_prompt,
    onboarding_window_state, prefs_state,
};
#[cfg(feature = "gdrive")]
use super::super::upload::gdrive_public_link_for_content;
use super::*;
use crate::document_texture::EditorTextures;
use crate::prefs_state::HostKeyPromptState;

#[test]
fn test_zoom_shortcuts_scale_only_the_editor_image() {
    const IMAGE_ZOOM_STEP: f32 = 1.2;
    for mut content in [
        WindowContent::Editor(Box::new(editor_state(120, 90))),
        WindowContent::Preferences(Box::new(prefs_state())),
        WindowContent::HostKeyPrompt(host_key_prompt()),
        WindowContent::Onboarding(onboarding_window_state()),
    ] {
        let ctx =
            create_egui_context(ThemeSetting::System).expect("the window context initializes");
        let window = content_name(&content);
        for (key, modifiers, image_zoom) in [
            (egui::Key::Equals, command_modifiers(), IMAGE_ZOOM_STEP),
            (egui::Key::Minus, command_modifiers(), 1.0),
            (egui::Key::Plus, command_shift_modifiers(), IMAGE_ZOOM_STEP),
            (egui::Key::Num0, command_modifiers(), 1.0),
        ] {
            for pressed in [true, false] {
                let event = egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                };
                let action = crate::test_support::run_frame(&ctx, vec![event], |ctx| {
                    draw_content(
                        ctx,
                        &mut content,
                        &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                        1.0,
                        UploadDestination::Sftp,
                        None,
                        &[],
                    )
                });
                assert_eq!(action, WindowRedrawAction::None);
                if let WindowContent::Editor(state) = &content {
                    assert_eq!(
                        state.zoom, image_zoom,
                        "image zoom for {key:?}, pressed={pressed}"
                    );
                }
                assert_eq!(
                    ctx.zoom_factor(),
                    1.0,
                    "{window} UI zoom for {key:?}, pressed={pressed}"
                );
            }
        }
    }
}

#[test]
fn test_should_request_redraw_skips_redraw_requested_and_follows_egui() {
    assert!(
        !should_request_redraw(&WindowEvent::RedrawRequested, true),
        "a redraw request must never schedule another redraw"
    );
    assert!(!should_request_redraw(&WindowEvent::RedrawRequested, false));

    let pointer = WindowEvent::CursorEntered {
        device_id: winit::event::DeviceId::dummy(),
    };
    assert!(should_request_redraw(&pointer, true));
    assert!(!should_request_redraw(&pointer, false));

    let keyboard = WindowEvent::ModifiersChanged(winit::event::Modifiers::default());
    assert!(should_request_redraw(&keyboard, true));
    assert!(!should_request_redraw(&keyboard, false));
}

#[test]
fn test_wants_window_drag_detects_the_start_drag_command() {
    assert!(
        wants_window_drag(&[egui::ViewportCommand::StartDrag]),
        "a StartDrag command asks the window to drag"
    );
    assert!(
        !wants_window_drag(&[]),
        "no commands ask for no window drag"
    );
    assert!(
        !wants_window_drag(&[egui::ViewportCommand::Focus, egui::ViewportCommand::Close]),
        "other commands do not ask for a window drag"
    );
}

#[test]
fn test_host_key_buttons_answer_the_waiting_request_once() {
    let cases = [
        (
            HostKeyStatus::Unknown {
                host: "files.example.com".to_string(),
                key_type: "ssh-ed25519".to_string(),
                fingerprint_sha256: "SHA256:c5".to_string(),
            },
            [
                ("trust_and_save", HostKeyDecision::TrustAndSave),
                ("cancel", HostKeyDecision::Cancel),
            ],
        ),
        (
            HostKeyStatus::Mismatch {
                host: "files.example.com".to_string(),
                key_type: "ssh-ed25519".to_string(),
                old_fingerprint: "SHA256:old".to_string(),
                new_fingerprint: "SHA256:new".to_string(),
            },
            [
                ("cancel", HostKeyDecision::Cancel),
                ("replace_key", HostKeyDecision::ReplaceAndContinue),
            ],
        ),
    ];

    for (status, buttons) in cases {
        for (key, expected) in buttons {
            let ctx = egui::Context::default();
            crate::editor_ui::configure_egui_fonts(&ctx);
            let (reply, mut receiver) = tokio::sync::oneshot::channel();
            let mut content =
                WindowContent::HostKeyPrompt(HostKeyPromptState::new(status.clone(), reply));
            assert_eq!(
                receiver.try_recv(),
                Err(TryRecvError::Empty),
                "the prompt must not answer before its buttons are used"
            );

            for _ in 0..2 {
                crate::test_support::run_frame(&ctx, Vec::new(), |ctx| {
                    draw_content(
                        ctx,
                        &mut content,
                        &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                        1.0,
                        UploadDestination::Sftp,
                        None,
                        &[],
                    )
                });
                assert_eq!(
                    receiver.try_recv(),
                    Err(TryRecvError::Empty),
                    "an idle prompt frame must not answer the request"
                );
            }
            assert_eq!(
                receiver.try_recv(),
                Err(TryRecvError::Empty),
                "the request must still wait immediately before the click"
            );
            let action = crate::test_support::click_widget(&ctx, key, |ctx| {
                draw_content(
                    ctx,
                    &mut content,
                    &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                    1.0,
                    UploadDestination::Sftp,
                    None,
                    &[],
                )
            });
            assert_eq!(action, WindowRedrawAction::HostKeyHandled);
            assert_eq!(
                receiver.try_recv(),
                Ok(expected),
                "the click must send exactly one decision"
            );
            drop(content);
            assert_eq!(
                receiver.try_recv(),
                Err(TryRecvError::Closed),
                "an answered prompt must not send a second decision"
            );
        }
    }

    let (reply, mut receiver) = tokio::sync::oneshot::channel();
    let content = WindowContent::HostKeyPrompt(HostKeyPromptState::new(
        HostKeyStatus::Unknown {
            host: "files.example.com".to_string(),
            key_type: "ssh-ed25519".to_string(),
            fingerprint_sha256: "SHA256:c5".to_string(),
        },
        reply,
    ));
    drop(content);
    assert_eq!(
        receiver.try_recv(),
        Ok(HostKeyDecision::Cancel),
        "dropping an unanswered prompt must cancel the waiting request"
    );
}

#[test]
fn test_schedule_from_repaint_delay_maps_zero_short_and_max_delays() {
    let now = std::time::Instant::now();

    assert_eq!(
        schedule_from_repaint_delay(now, std::time::Duration::ZERO),
        RepaintSchedule::Immediate
    );
    assert_eq!(
        schedule_from_repaint_delay(now, std::time::Duration::from_millis(500)),
        RepaintSchedule::After(now + std::time::Duration::from_millis(500))
    );
    assert_eq!(
        schedule_from_repaint_delay(now, std::time::Duration::MAX),
        RepaintSchedule::Never
    );
}

#[cfg(feature = "gdrive")]
fn destination_key(destination: UploadDestination) -> &'static str {
    match destination {
        UploadDestination::Sftp => "destination_sftp",
        UploadDestination::GDrive => "destination_gdrive",
    }
}

#[cfg(feature = "gdrive")]
fn expected_upload(destination: UploadDestination) -> EditorAction {
    EditorAction::Upload(destination)
}

#[cfg(feature = "gdrive")]
fn editor_action(result: WindowRedrawAction) -> EditorAction {
    match result {
        WindowRedrawAction::Editor(action) => action,
        other => panic!("expected an editor action, got {other:?}"),
    }
}

#[cfg(feature = "gdrive")]
#[test]
fn test_upload_selection_reaches_open_and_new_editors() {
    for (initial, selected) in [
        (UploadDestination::Sftp, UploadDestination::GDrive),
        (UploadDestination::GDrive, UploadDestination::Sftp),
    ] {
        let mut host = WindowHost::new(initial);
        assert_eq!(
            host.upload_destination, initial,
            "the host must seed the session destination"
        );

        let first_ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&first_ctx);
        crate::icons::install(&first_ctx).expect("the embedded icon masks install");
        let second_ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&second_ctx);
        crate::icons::install(&second_ctx).expect("the embedded icon masks install");
        let third_ctx = egui::Context::default();
        crate::editor_ui::configure_egui_fonts(&third_ctx);
        crate::icons::install(&third_ctx).expect("the embedded icon masks install");

        let mut first = WindowContent::Editor(Box::new(editor_state(40, 30)));
        let mut second = WindowContent::Editor(Box::new(editor_state(40, 30)));

        crate::test_support::click_widget(&first_ctx, "upload_menu", |ctx| {
            draw_content(
                ctx,
                &mut first,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                2.0,
                host.upload_destination,
                None,
                &[],
            )
        });
        crate::test_support::run_frame(&first_ctx, Vec::new(), |ctx| {
            draw_content(
                ctx,
                &mut first,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                2.0,
                host.upload_destination,
                None,
                &[],
            )
        });
        let action = crate::test_support::click_widget(&first_ctx, "gdrive_public_link", |ctx| {
            draw_content(
                ctx,
                &mut first,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                2.0,
                host.upload_destination,
                None,
                &[],
            )
        });
        assert!(
            matches!(action, WindowRedrawAction::None),
            "toggling Public link must make no request"
        );
        assert_eq!(gdrive_public_link_for_content(&first), Some(true));

        let action =
            crate::test_support::click_widget(&first_ctx, destination_key(selected), |ctx| {
                draw_content(
                    ctx,
                    &mut first,
                    &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                    2.0,
                    host.upload_destination,
                    None,
                    &[],
                )
            });
        assert_eq!(
            editor_action(action),
            EditorAction::SelectUploadDestination(selected)
        );

        host.set_upload_destination(selected);
        assert_eq!(host.upload_destination, selected);

        let action = crate::test_support::click_widget(&second_ctx, "upload", |ctx| {
            draw_content(
                ctx,
                &mut second,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                2.0,
                host.upload_destination,
                None,
                &[],
            )
        });
        assert_eq!(editor_action(action), expected_upload(selected));

        let mut third = WindowContent::Editor(Box::new(editor_state(40, 30)));
        let action = crate::test_support::click_widget(&third_ctx, "upload", |ctx| {
            draw_content(
                ctx,
                &mut third,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                2.0,
                host.upload_destination,
                None,
                &[],
            )
        });
        assert_eq!(editor_action(action), expected_upload(selected));

        assert_eq!(gdrive_public_link_for_content(&first), Some(true));
        assert_eq!(gdrive_public_link_for_content(&second), Some(false));
        assert_eq!(gdrive_public_link_for_content(&third), Some(false));
    }
}

#[test]
fn test_transparent_surface_prefers_premultiplied_alpha() {
    assert_eq!(
        transparent_alpha_mode(&[
            wgpu::CompositeAlphaMode::Opaque,
            wgpu::CompositeAlphaMode::PostMultiplied,
        ]),
        Ok(wgpu::CompositeAlphaMode::PostMultiplied),
        "Metal offers postmultiplied alpha for a transparent overlay"
    );
    assert_eq!(
        transparent_alpha_mode(&[
            wgpu::CompositeAlphaMode::PostMultiplied,
            wgpu::CompositeAlphaMode::PreMultiplied,
        ]),
        Ok(wgpu::CompositeAlphaMode::PreMultiplied)
    );
    assert!(
        transparent_alpha_mode(&[wgpu::CompositeAlphaMode::Opaque]).is_err(),
        "an opaque-only surface cannot show the overlay"
    );
}
