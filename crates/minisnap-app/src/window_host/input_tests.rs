use minisnap_core::config::{AppConfig, ThemeSetting, UploadDestination};
use minisnap_core::document::Annotation;

use super::super::surface::{WindowRedrawAction, create_egui_context, draw_content};
use super::super::test_helpers::{
    command_modifiers, command_shift_modifiers, content_name, editor_state, host_key_prompt,
    onboarding_window_state, prefs_state, run_window_frame,
};
use super::*;
use crate::document_texture::EditorTextures;
use crate::editor_state::{
    ActiveDraft, ArrowDraft, CropDraft, CropDrag, TextDraft, TextPlacement, ToolKind,
};
use crate::editor_ui::EditorAction;
use crate::events::ShortcutKind;
use crate::prefs_state::{ConfigOverwritePrompt, PrefsTab};
use crate::prefs_ui::{PrefsAction, draw_prefs_ui};
use crate::test_support::pointer_button;
use winit::event::ElementState;
use winit::keyboard::{Key, KeyCode, PhysicalKey};

/// An editor whose only arrow crosses the image centre.
fn editor_with_arrow() -> WindowContent {
    let mut state = editor_state(200, 150);
    state.document.annotations.push(Annotation::Arrow {
        start: [20.0, 75.0],
        end: [180.0, 75.0],
        color: [229, 57, 53, 255],
        stroke_width: 4.0,
    });
    WindowContent::Editor(Box::new(state))
}

/// Press the arrow body with the primary button and leave it down.
fn press_arrow_body(ctx: &egui::Context, content: &mut WindowContent) {
    run_window_frame(ctx, content, Vec::new());
    let image = crate::test_support::widget_rect("image").expect("the image is recorded");
    let press = image.center();
    run_window_frame(
        ctx,
        content,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, egui::PointerButton::Primary, true),
        ],
    );
    assert!(
        matches!(content, WindowContent::Editor(state) if matches!(state.active_draft, Some(ActiveDraft::AnnotationDrag { .. }))),
        "the press on the arrow must arm an annotation drag"
    );
}

fn draw_prefs_content(ctx: &egui::Context, content: &mut WindowContent) -> PrefsAction {
    match content {
        WindowContent::Preferences(state) => draw_prefs_ui(ctx, state),
        WindowContent::Editor(_)
        | WindowContent::HostKeyPrompt(_)
        | WindowContent::Onboarding(_)
        | WindowContent::Selection(_)
        | WindowContent::RecordingPanel(_)
        | WindowContent::Clip(_) => PrefsAction::None,
    }
}

fn character_key(text: &str) -> Key {
    Key::Character(text.into())
}

/// Run the native-input helper with the given Command key and return what it
/// queued for egui.
fn recorded_command_events(
    content: &WindowContent,
    physical: PhysicalKey,
    state: ElementState,
    repeat: bool,
    modifiers: egui::Modifiers,
) -> (bool, Vec<egui::Event>) {
    let (consumed, events, _) = recorded_command_events_with_history(
        content,
        physical,
        state,
        repeat,
        modifiers,
        Vec::new(),
    );
    (consumed, events)
}

/// Run the native-input helper with the physical keys still awaiting a release.
fn recorded_command_events_with_history(
    content: &WindowContent,
    physical: PhysicalKey,
    state: ElementState,
    repeat: bool,
    modifiers: egui::Modifiers,
    mut queued: Vec<KeyCode>,
) -> (bool, Vec<egui::Event>, Vec<KeyCode>) {
    let mut input = egui::RawInput {
        modifiers,
        ..Default::default()
    };
    let consumed =
        queue_recording_command(content, &mut input, physical, state, repeat, &mut queued);
    (consumed, input.events, queued)
}

fn arm_area(ctx: &egui::Context, content: &mut WindowContent) {
    let action = crate::test_support::click_widget(ctx, "record_area", |ctx| {
        draw_prefs_content(ctx, content)
    });
    assert_eq!(
        action,
        PrefsAction::None,
        "arming the recorder must make no request"
    );
    assert_eq!(recording_kind(content), Some(ShortcutKind::CaptureArea));
}

fn recording_kind(content: &WindowContent) -> Option<ShortcutKind> {
    match content {
        WindowContent::Preferences(state) => state.recording,
        other => panic!("expected a preferences window, got {}", content_name(other)),
    }
}

fn capture_area_spec(content: &WindowContent) -> String {
    match content {
        WindowContent::Preferences(state) => state.capture_area_hotkey.clone(),
        other => panic!("expected a preferences window, got {}", content_name(other)),
    }
}

fn capture_fullscreen_spec(content: &WindowContent) -> String {
    match content {
        WindowContent::Preferences(state) => state.capture_fullscreen_hotkey.clone(),
        other => panic!("expected a preferences window, got {}", content_name(other)),
    }
}

fn assert_ordinary_command_input(content: &WindowContent) {
    let (consumed, events) = recorded_command_events(
        content,
        PhysicalKey::Code(KeyCode::KeyC),
        ElementState::Pressed,
        false,
        command_modifiers(),
    );
    assert!(
        !consumed,
        "Command input outside the armed recorder must stay with egui-winit"
    );
    assert!(
        events.is_empty(),
        "the helper must not queue events outside the armed recorder"
    );
}

#[test]
fn test_recording_command_keys_reach_the_recorder_as_key_presses() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut content = WindowContent::Preferences(Box::new(prefs_state()));

    for (physical, modifiers, expected) in [
        (PhysicalKey::Code(KeyCode::KeyC), command_modifiers(), "⌘C"),
        (PhysicalKey::Code(KeyCode::KeyX), command_modifiers(), "⌘X"),
        (PhysicalKey::Code(KeyCode::KeyV), command_modifiers(), "⌘V"),
        (
            PhysicalKey::Code(KeyCode::KeyV),
            command_shift_modifiers(),
            "⇧⌘V",
        ),
    ] {
        arm_area(&ctx, &mut content);
        let (consumed, events) =
            recorded_command_events(&content, physical, ElementState::Pressed, false, modifiers);
        assert!(
            consumed,
            "a Command key while armed must be claimed by the recorder"
        );
        assert_eq!(
            events.len(),
            1,
            "recording must queue one key press instead of clipboard translation"
        );
        assert!(
            matches!(&events[0], egui::Event::Key { pressed: true, .. }),
            "the queued event must be a key press"
        );
        assert!(
            !events.iter().any(|event| matches!(
                event,
                egui::Event::Paste(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::Text(_)
            )),
            "recording must not queue clipboard or text events"
        );

        // The release still belongs to the armed recorder when both events are
        // collected before the next frame, as a real event batch does.
        let (release_consumed, release) =
            recorded_command_events(&content, physical, ElementState::Released, false, modifiers);
        assert!(release_consumed, "the paired release must be claimed too");

        let action = crate::test_support::run_frame(&ctx, events, |ctx| {
            draw_prefs_content(ctx, &mut content)
        });
        assert_eq!(action, PrefsAction::None);
        assert_eq!(capture_area_spec(&content), expected);

        let action = crate::test_support::run_frame(&ctx, release, |ctx| {
            draw_prefs_content(ctx, &mut content)
        });
        assert_eq!(action, PrefsAction::None);
        assert_eq!(
            capture_area_spec(&content),
            expected,
            "a release must not change the recorded shortcut"
        );
    }

    arm_area(&ctx, &mut content);
    let before = capture_area_spec(&content);
    let (consumed, events) = recorded_command_events(
        &content,
        PhysicalKey::Code(KeyCode::KeyC),
        ElementState::Pressed,
        true,
        command_modifiers(),
    );
    assert!(
        consumed,
        "a native repeat of a Command key must be suppressed while armed"
    );
    assert!(
        events.is_empty(),
        "a native repeat must not queue another press"
    );
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(capture_area_spec(&content), before);
    assert_eq!(recording_kind(&content), Some(ShortcutKind::CaptureArea));

    let (consumed, events) = recorded_command_events(
        &content,
        PhysicalKey::Code(KeyCode::ArrowLeft),
        ElementState::Pressed,
        false,
        command_modifiers(),
    );
    assert!(
        consumed,
        "an unsupported Command key must be suppressed while armed"
    );
    assert!(
        events.is_empty(),
        "an unsupported Command key must queue nothing"
    );
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(capture_area_spec(&content), before);
    assert_eq!(recording_kind(&content), Some(ShortcutKind::CaptureArea));

    let (consumed, events) = recorded_command_events(
        &content,
        PhysicalKey::Code(KeyCode::Numpad5),
        ElementState::Pressed,
        false,
        command_modifiers(),
    );
    assert!(consumed);
    let (_, release) = recorded_command_events(
        &content,
        PhysicalKey::Code(KeyCode::Numpad5),
        ElementState::Released,
        false,
        command_modifiers(),
    );
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    let _ =
        crate::test_support::run_frame(&ctx, release, |ctx| draw_prefs_content(ctx, &mut content));
    let numpad = capture_area_spec(&content);
    assert_eq!(numpad, "⌘5");

    arm_area(&ctx, &mut content);
    let (consumed, events) = recorded_command_events(
        &content,
        PhysicalKey::Code(KeyCode::Digit5),
        ElementState::Pressed,
        false,
        command_modifiers(),
    );
    assert!(consumed);
    let (_, release) = recorded_command_events(
        &content,
        PhysicalKey::Code(KeyCode::Digit5),
        ElementState::Released,
        false,
        command_modifiers(),
    );
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    let _ =
        crate::test_support::run_frame(&ctx, release, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(
        capture_area_spec(&content),
        numpad,
        "a numpad digit must record the top-row digit binding"
    );

    assert_ordinary_command_input(&WindowContent::Preferences(Box::new(prefs_state())));

    let mut prompt_state = prefs_state();
    prompt_state.recording = Some(ShortcutKind::CaptureArea);
    prompt_state.pending_overwrite = Some(ConfigOverwritePrompt::Malformed(
        "broken config".to_string(),
    ));
    assert_ordinary_command_input(&WindowContent::Preferences(Box::new(prompt_state)));

    assert_ordinary_command_input(&WindowContent::Editor(Box::new(editor_state(40, 30))));

    arm_area(&ctx, &mut content);
    let (consumed, events) = recorded_command_events(
        &content,
        PhysicalKey::Code(KeyCode::KeyC),
        ElementState::Pressed,
        false,
        egui::Modifiers::default(),
    );
    assert!(
        !consumed,
        "unmodified input must take the normal egui-winit path"
    );
    assert!(events.is_empty());
    assert_eq!(
        recording_kind(&content),
        Some(ShortcutKind::CaptureArea),
        "an unmodified key must leave the recorder listening"
    );
}

#[test]
fn test_losing_window_focus_disarms_the_recorder_at_once() {
    let mut content = WindowContent::Preferences(Box::new(prefs_state()));
    let WindowContent::Preferences(state) = &mut content else {
        panic!("expected a preferences window");
    };
    state.recording = Some(ShortcutKind::CaptureArea);

    disarm_recording_on_focus_loss(&mut content);

    let WindowContent::Preferences(state) = &mut content else {
        panic!("expected a preferences window");
    };
    assert_eq!(
        state.recording, None,
        "losing window focus must stop the recorder"
    );
    assert!(
        !state.record_registered_hotkey(ShortcutKind::CaptureArea, &AppConfig::default().hotkeys),
        "a focus loss must let a registered capture run without another frame"
    );
}

#[test]
fn test_primary_press_detects_only_a_stale_editor_gesture() {
    let mut live = editor_state(100, 80);
    live.active_draft = Some(ActiveDraft::Arrow(ArrowDraft {
        start: [20.0, 20.0],
        end: [30.0, 30.0],
    }));
    assert!(
        has_stale_canvas_gesture(&WindowContent::Editor(Box::new(live))),
        "an editor with a live gesture must be treated as stale"
    );

    let mut settled = editor_state(100, 80);
    settled.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [20.0, 30.0],
            rotation_radians: 0.0,
        },
        content: "kept".to_string(),
        editing: None,
        field_needs_reset: true,
    }));
    assert!(
        !has_stale_canvas_gesture(&WindowContent::Editor(Box::new(settled))),
        "a text draft survives a release and is not stale"
    );

    assert!(
        !has_stale_canvas_gesture(&WindowContent::Preferences(Box::new(prefs_state()))),
        "Preferences has no canvas gesture"
    );
    assert!(
        !has_stale_canvas_gesture(&WindowContent::HostKeyPrompt(host_key_prompt())),
        "the host key dialog has no canvas gesture"
    );
}

#[test]
fn test_pending_release_matches_the_live_gesture() {
    let mut crop = editor_state(100, 80);
    crop.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [10.0, 10.0],
            current: [50.0, 50.0],
        },
        drag: Some(CropDrag::New {
            anchor: [10.0, 10.0],
        }),
    });
    let crop = WindowContent::Editor(Box::new(crop));
    assert!(!has_pending_release(&[], &crop), "an empty queue is clean");
    assert!(
        !has_pending_release(
            &[pointer_button(
                egui::Pos2::ZERO,
                egui::PointerButton::Primary,
                true
            )],
            &crop,
        ),
        "a queued press is not a release"
    );
    assert!(
        has_pending_release(
            &[pointer_button(
                egui::Pos2::ZERO,
                egui::PointerButton::Primary,
                false
            )],
            &crop,
        ),
        "a queued primary release postpones the interrupt"
    );
    assert!(
        has_pending_release(
            &[pointer_button(
                egui::Pos2::ZERO,
                egui::PointerButton::Secondary,
                false
            )],
            &crop,
        ),
        "a crop drag accepts any button, so a secondary release counts"
    );

    let mut shape = editor_state(100, 80);
    shape.active_draft = Some(ActiveDraft::Arrow(ArrowDraft {
        start: [10.0, 10.0],
        end: [20.0, 20.0],
    }));
    let shape = WindowContent::Editor(Box::new(shape));
    assert!(
        !has_pending_release(
            &[pointer_button(
                egui::Pos2::ZERO,
                egui::PointerButton::Secondary,
                false
            )],
            &shape,
        ),
        "a secondary release does not end an arrow or highlight"
    );
    assert!(
        has_pending_release(
            &[pointer_button(
                egui::Pos2::ZERO,
                egui::PointerButton::Primary,
                false
            )],
            &shape,
        ),
        "a primary release ends an arrow or highlight"
    );

    let prefs = WindowContent::Preferences(Box::new(prefs_state()));
    assert!(
        has_pending_release(
            &[pointer_button(
                egui::Pos2::ZERO,
                egui::PointerButton::Secondary,
                false
            )],
            &prefs,
        ),
        "content without a canvas gesture keeps any-button completions"
    );
}

#[test]
fn test_a_secondary_release_does_not_defer_a_pending_shape_press() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the window context initializes");
    let mut content = WindowContent::Editor(Box::new(editor_state(200, 150)));
    run_window_frame(&ctx, &mut content, Vec::new());
    let image = crate::test_support::widget_rect("image").expect("the image is recorded");
    let press = image.center();
    run_window_frame(
        &ctx,
        &mut content,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, egui::PointerButton::Primary, true),
        ],
    );
    let WindowContent::Editor(state) = &content else {
        panic!("expected an editor window");
    };
    assert!(
        state.active_draft.is_none(),
        "a press below the drag threshold starts no draft"
    );
    assert!(
        has_stale_canvas_gesture(&content),
        "the primary press still owns a potential shape"
    );

    let mut queued = vec![pointer_button(press, egui::PointerButton::Secondary, false)];
    assert!(
        settle_queue_on_focus_loss(&mut queued, &content),
        "a secondary release must not defer the interrupt of a pending shape"
    );
}

#[test]
fn test_pointer_reset_frame_holds_the_rest_of_the_batch() {
    let move_and_press = vec![
        egui::Event::PointerMoved(egui::pos2(10.0, 20.0)),
        pointer_button(egui::pos2(10.0, 20.0), egui::PointerButton::Primary, true),
    ];
    let mut events = move_and_press.clone();
    let held = split_pointer_reset_frame(&mut events);
    assert_eq!(
        events,
        vec![egui::Event::PointerGone],
        "the reset frame carries only the pointer gone"
    );
    assert_eq!(
        held, move_and_press,
        "the rest of the batch waits for the next frame"
    );

    let mut empty: Vec<egui::Event> = Vec::new();
    let held = split_pointer_reset_frame(&mut empty);
    assert!(held.is_empty());
    assert_eq!(empty, vec![egui::Event::PointerGone]);

    let mut queued = vec![egui::Event::Text("trailing".to_string())];
    assert!(
        restore_held_events(&mut queued, move_and_press.clone()),
        "the held events must be restored"
    );
    assert_eq!(
        queued[..2],
        move_and_press[..],
        "the held events go to the front of the queue"
    );
    assert_eq!(
        queued[2],
        egui::Event::Text("trailing".to_string()),
        "events already queued stay behind the held batch"
    );
    let mut empty_queue = Vec::new();
    assert!(
        !restore_held_events(&mut empty_queue, Vec::new()),
        "an empty held batch restores nothing"
    );
    assert!(empty_queue.is_empty());
}

#[test]
fn test_focus_loss_settles_a_release_before_a_trailing_press() {
    let mut shape = editor_state(100, 80);
    shape.active_draft = Some(ActiveDraft::Arrow(ArrowDraft {
        start: [10.0, 10.0],
        end: [20.0, 20.0],
    }));
    let content = WindowContent::Editor(Box::new(shape));

    let mut trailing = vec![
        pointer_button(egui::Pos2::ZERO, egui::PointerButton::Primary, false),
        pointer_button(egui::Pos2::ZERO, egui::PointerButton::Primary, true),
    ];
    assert!(
        !settle_queue_on_focus_loss(&mut trailing, &content),
        "a queued release must not be interrupted away"
    );
    assert_eq!(
        trailing,
        vec![pointer_button(
            egui::Pos2::ZERO,
            egui::PointerButton::Primary,
            false
        )],
        "the press after the last release must be dropped"
    );

    let mut press_only = vec![pointer_button(
        egui::Pos2::ZERO,
        egui::PointerButton::Primary,
        true,
    )];
    assert!(
        settle_queue_on_focus_loss(&mut press_only, &content),
        "a lone press must interrupt the stale gesture"
    );
    assert!(press_only.is_empty(), "the lone press must be dropped");

    let mut answered = vec![
        pointer_button(egui::Pos2::ZERO, egui::PointerButton::Primary, true),
        pointer_button(egui::Pos2::ZERO, egui::PointerButton::Primary, false),
    ];
    assert!(!settle_queue_on_focus_loss(&mut answered, &content));
    assert_eq!(
        answered,
        vec![
            pointer_button(egui::Pos2::ZERO, egui::PointerButton::Primary, true),
            pointer_button(egui::Pos2::ZERO, egui::PointerButton::Primary, false),
        ],
        "an answered press must stay"
    );

    let mut empty: Vec<egui::Event> = Vec::new();
    assert!(
        settle_queue_on_focus_loss(&mut empty, &content),
        "an empty queue interrupts the stale gesture"
    );
}

#[test]
fn test_unanswered_presses_are_dropped_per_button() {
    let mut lone_secondary = vec![pointer_button(
        egui::Pos2::ZERO,
        egui::PointerButton::Secondary,
        true,
    )];
    drop_unanswered_presses(&mut lone_secondary);
    assert!(
        lone_secondary.is_empty(),
        "a lone secondary press must be dropped"
    );

    let mut answered = vec![
        pointer_button(egui::Pos2::ZERO, egui::PointerButton::Secondary, true),
        pointer_button(egui::Pos2::ZERO, egui::PointerButton::Secondary, false),
    ];
    drop_unanswered_presses(&mut answered);
    assert_eq!(
        answered,
        vec![
            pointer_button(egui::Pos2::ZERO, egui::PointerButton::Secondary, true),
            pointer_button(egui::Pos2::ZERO, egui::PointerButton::Secondary, false),
        ],
        "a secondary press answered by its own release must stay"
    );

    let mut mixed = vec![
        pointer_button(egui::Pos2::ZERO, egui::PointerButton::Primary, true),
        pointer_button(egui::Pos2::ZERO, egui::PointerButton::Secondary, false),
    ];
    drop_unanswered_presses(&mut mixed);
    assert_eq!(
        mixed,
        vec![pointer_button(
            egui::Pos2::ZERO,
            egui::PointerButton::Secondary,
            false
        )],
        "a primary press answered only by a secondary release must go"
    );

    let text = egui::Event::Text("a".to_string());
    let mut other = vec![text.clone()];
    drop_unanswered_presses(&mut other);
    assert_eq!(
        other,
        vec![text],
        "a queue with no pointer events must be untouched"
    );
}

#[test]
fn test_interrupt_content_gesture_clears_the_editor_only() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the window context initializes");
    let mut content = WindowContent::Editor(Box::new(editor_state(100, 80)));
    let selection = CropDraft {
        anchor: [10.0, 10.0],
        current: [50.0, 50.0],
    };
    let WindowContent::Editor(state) = &mut content else {
        panic!("expected an editor window");
    };
    state.active_draft = Some(ActiveDraft::Crop {
        draft: selection,
        drag: Some(CropDrag::New {
            anchor: [10.0, 10.0],
        }),
    });

    let mut needs_pointer_reset = false;
    interrupt_content_gesture(&mut content, &ctx, &mut needs_pointer_reset);
    assert!(
        needs_pointer_reset,
        "the editor interrupt asks for a pointer reset frame"
    );

    let WindowContent::Editor(state) = &content else {
        panic!("expected an editor window");
    };
    assert_eq!(
        state.active_draft,
        Some(ActiveDraft::Crop {
            draft: selection,
            drag: None,
        }),
        "the interrupt ends the editor drag and keeps its crop selection"
    );

    let mut prefs_content = WindowContent::Preferences(Box::new(prefs_state()));
    let WindowContent::Preferences(state) = &mut prefs_content else {
        panic!("expected a preferences window");
    };
    state.recording = Some(ShortcutKind::CaptureArea);
    let mut prefs_reset = false;
    interrupt_content_gesture(&mut prefs_content, &ctx, &mut prefs_reset);
    assert!(
        prefs_reset,
        "Preferences also asks for a pointer reset frame"
    );
    let WindowContent::Preferences(state) = &prefs_content else {
        panic!("expected a preferences window");
    };
    assert_eq!(
        state.recording,
        Some(ShortcutKind::CaptureArea),
        "the interrupt must leave a Preferences recorder alone"
    );
}

#[test]
fn test_replacement_press_after_an_interrupt_reaches_save() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the window context initializes");
    let mut content = editor_with_arrow();
    press_arrow_body(&ctx, &mut content);

    let mut needs_pointer_reset = false;
    interrupt_content_gesture(&mut content, &ctx, &mut needs_pointer_reset);
    assert!(needs_pointer_reset, "the lost press asks for a reset");

    let save = crate::test_support::widget_rect("save")
        .expect("the save button is recorded")
        .center();
    let mut events = vec![
        egui::Event::PointerMoved(save),
        pointer_button(save, egui::PointerButton::Primary, true),
    ];
    let held = split_pointer_reset_frame(&mut events);
    assert_eq!(
        events,
        vec![egui::Event::PointerGone],
        "the reset frame holds only the pointer gone"
    );
    assert_eq!(
        run_window_frame(&ctx, &mut content, events),
        WindowRedrawAction::None,
        "the reset frame asks for no action"
    );
    let mut next = Vec::new();
    assert!(
        restore_held_events(&mut next, held),
        "the held press must reach the next frame"
    );
    run_window_frame(&ctx, &mut content, std::mem::take(&mut next));
    assert_eq!(
        run_window_frame(
            &ctx,
            &mut content,
            vec![pointer_button(save, egui::PointerButton::Primary, false)]
        ),
        WindowRedrawAction::Editor(EditorAction::Save),
        "the first click after the lost press must reach Save"
    );
}

#[test]
fn test_focus_interrupt_with_queued_pointer_motion_reaches_save() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the window context initializes");
    let mut content = editor_with_arrow();
    press_arrow_body(&ctx, &mut content);

    let mut needs_pointer_reset = false;
    interrupt_content_gesture(&mut content, &ctx, &mut needs_pointer_reset);
    assert!(needs_pointer_reset, "the lost press asks for a reset");

    let save = crate::test_support::widget_rect("save")
        .expect("the save button is recorded")
        .center();
    // The motion arrives after the interrupt, as it does when focus returns.
    let mut events = vec![egui::Event::PointerMoved(save)];
    let held = split_pointer_reset_frame(&mut events);
    assert_eq!(
        events,
        vec![egui::Event::PointerGone],
        "the reset frame holds only the pointer gone"
    );
    run_window_frame(&ctx, &mut content, events);
    let mut next = Vec::new();
    assert!(
        restore_held_events(&mut next, held),
        "the queued motion must reach the next frame"
    );
    run_window_frame(&ctx, &mut content, std::mem::take(&mut next));

    let action = crate::test_support::click_widget(&ctx, "save", |ctx| {
        draw_content(
            ctx,
            &mut content,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            2.0,
            UploadDestination::Sftp,
            None,
            &[],
        )
    });
    assert_eq!(
        action,
        WindowRedrawAction::Editor(EditorAction::Save),
        "the first click after focus returns must reach Save"
    );
}

#[test]
fn test_queued_command_release_keeps_the_pressed_key_identity() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut content = WindowContent::Preferences(Box::new(prefs_state()));

    arm_area(&ctx, &mut content);
    let (consumed, events, queued) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyQ),
        ElementState::Pressed,
        false,
        command_modifiers(),
        Vec::new(),
    );
    assert!(consumed, "the Command press must be claimed");
    assert_eq!(
        queued,
        vec![KeyCode::KeyQ],
        "the queued press must remember its physical key"
    );
    let action =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(action, PrefsAction::None);
    assert_eq!(capture_area_spec(&content), "⌘Q");
    assert_eq!(recording_kind(&content), None);

    let (consumed, release, queued) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyQ),
        ElementState::Released,
        false,
        command_modifiers(),
        queued,
    );
    assert!(
        consumed,
        "the release must be consumed after the recorder stops listening"
    );
    assert!(queued.is_empty(), "the remembered key must be forgotten");
    assert_eq!(
        release,
        vec![egui::Event::Key {
            key: egui::Key::Q,
            physical_key: Some(egui::Key::Q),
            pressed: false,
            repeat: false,
            modifiers: command_modifiers(),
        }],
        "the release must use the egui key of the press"
    );
    let _ =
        crate::test_support::run_frame(&ctx, release, |ctx| draw_prefs_content(ctx, &mut content));

    let action = crate::test_support::click_widget(&ctx, "record_fullscreen", |ctx| {
        draw_prefs_content(ctx, &mut content)
    });
    assert_eq!(action, PrefsAction::None);
    assert_eq!(
        recording_kind(&content),
        Some(ShortcutKind::CaptureFullscreen)
    );
    let (consumed, events, _) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyQ),
        ElementState::Pressed,
        false,
        command_modifiers(),
        Vec::new(),
    );
    assert!(consumed, "the same chord must be claimed again");
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(
        capture_fullscreen_spec(&content),
        "⌘Q",
        "the same chord must record again instead of being ignored as a repeat"
    );
}

#[test]
fn test_two_queued_command_presses_release_independently() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut content = WindowContent::Preferences(Box::new(prefs_state()));

    arm_area(&ctx, &mut content);
    let (consumed, events, queued) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyQ),
        ElementState::Pressed,
        false,
        command_modifiers(),
        Vec::new(),
    );
    assert!(consumed);
    assert_eq!(queued, vec![KeyCode::KeyQ]);
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(capture_area_spec(&content), "⌘Q");

    let action = crate::test_support::click_widget(&ctx, "record_fullscreen", |ctx| {
        draw_prefs_content(ctx, &mut content)
    });
    assert_eq!(action, PrefsAction::None);
    assert_eq!(
        recording_kind(&content),
        Some(ShortcutKind::CaptureFullscreen)
    );
    let (consumed, events, queued) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyW),
        ElementState::Pressed,
        false,
        command_modifiers(),
        queued,
    );
    assert!(consumed);
    assert_eq!(
        queued,
        vec![KeyCode::KeyQ, KeyCode::KeyW],
        "a second press must not overwrite the first pending release"
    );
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(capture_fullscreen_spec(&content), "⌘W");

    let (consumed, release, queued) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyQ),
        ElementState::Released,
        false,
        command_modifiers(),
        queued,
    );
    assert!(consumed, "the first release must be claimed");
    assert_eq!(queued, vec![KeyCode::KeyW]);
    assert_eq!(
        release,
        vec![egui::Event::Key {
            key: egui::Key::Q,
            physical_key: Some(egui::Key::Q),
            pressed: false,
            repeat: false,
            modifiers: command_modifiers(),
        }],
        "the first release must use the egui key of its press"
    );

    let (consumed, release, queued) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyW),
        ElementState::Released,
        false,
        command_modifiers(),
        queued,
    );
    assert!(consumed, "the second release must be claimed");
    assert!(queued.is_empty(), "both pending releases must be forgotten");
    assert_eq!(
        release,
        vec![egui::Event::Key {
            key: egui::Key::W,
            physical_key: Some(egui::Key::W),
            pressed: false,
            repeat: false,
            modifiers: command_modifiers(),
        }],
        "the second release must use the egui key of its press"
    );
}

#[test]
fn test_repeats_of_an_outstanding_recorder_press_are_consumed() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut content = WindowContent::Preferences(Box::new(prefs_state()));

    arm_area(&ctx, &mut content);
    let (consumed, events, queued) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyY),
        ElementState::Pressed,
        false,
        command_modifiers(),
        Vec::new(),
    );
    assert!(consumed);
    assert_eq!(queued, vec![KeyCode::KeyY]);
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(capture_area_spec(&content), "⌘Y");

    let mut queued = queued;
    for _ in 0..2 {
        let (consumed, events, next_queued) = recorded_command_events_with_history(
            &content,
            PhysicalKey::Code(KeyCode::KeyY),
            ElementState::Pressed,
            true,
            command_modifiers(),
            queued,
        );
        assert!(
            consumed,
            "a native repeat of an outstanding press must be consumed"
        );
        assert!(
            events.is_empty(),
            "a native repeat must not queue another press"
        );
        assert_eq!(
            next_queued,
            vec![KeyCode::KeyY],
            "a native repeat must keep the pending set unchanged"
        );
        queued = next_queued;
    }

    let (consumed, release, queued) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyY),
        ElementState::Released,
        false,
        command_modifiers(),
        queued,
    );
    assert!(consumed);
    assert!(queued.is_empty());
    assert_eq!(
        release,
        vec![egui::Event::Key {
            key: egui::Key::Y,
            physical_key: Some(egui::Key::Y),
            pressed: false,
            repeat: false,
            modifiers: command_modifiers(),
        }],
        "the release must use the egui key of the press"
    );
    let _ =
        crate::test_support::run_frame(&ctx, release, |ctx| draw_prefs_content(ctx, &mut content));

    let action = crate::test_support::click_widget(&ctx, "record_fullscreen", |ctx| {
        draw_prefs_content(ctx, &mut content)
    });
    assert_eq!(action, PrefsAction::None);
    assert_eq!(
        recording_kind(&content),
        Some(ShortcutKind::CaptureFullscreen)
    );
    let (consumed, events, _) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyZ),
        ElementState::Pressed,
        false,
        command_modifiers(),
        Vec::new(),
    );
    assert!(consumed);
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(
        capture_fullscreen_spec(&content),
        "⌘Z",
        "a fresh chord on the physical key of the repeated logical name must record"
    );
}

#[test]
fn test_command_w_requests_close_for_each_window_kind() {
    for content in [
        WindowContent::Editor(Box::new(editor_state(40, 30))),
        WindowContent::Preferences(Box::new(prefs_state())),
        WindowContent::HostKeyPrompt(host_key_prompt()),
        WindowContent::Onboarding(onboarding_window_state()),
    ] {
        let window = content_name(&content);
        assert!(
            is_close_shortcut(
                &content,
                &character_key("w"),
                PhysicalKey::Code(KeyCode::KeyW),
                ElementState::Pressed,
                false,
                command_modifiers(),
            ),
            "Command-W must close a {window} window"
        );
    }
}

#[test]
fn test_close_shortcut_rejects_other_key_events() {
    let content = WindowContent::Editor(Box::new(editor_state(40, 30)));
    let rows = [
        (
            "native repeat",
            "w",
            PhysicalKey::Code(KeyCode::KeyW),
            ElementState::Pressed,
            true,
            command_modifiers(),
        ),
        (
            "release",
            "w",
            PhysicalKey::Code(KeyCode::KeyW),
            ElementState::Released,
            false,
            command_modifiers(),
        ),
        (
            "shift",
            "w",
            PhysicalKey::Code(KeyCode::KeyW),
            ElementState::Pressed,
            false,
            command_shift_modifiers(),
        ),
        (
            "alt",
            "w",
            PhysicalKey::Code(KeyCode::KeyW),
            ElementState::Pressed,
            false,
            egui::Modifiers {
                alt: true,
                ..command_modifiers()
            },
        ),
        (
            "ctrl",
            "w",
            PhysicalKey::Code(KeyCode::KeyW),
            ElementState::Pressed,
            false,
            egui::Modifiers {
                ctrl: true,
                ..command_modifiers()
            },
        ),
        (
            "plain W",
            "w",
            PhysicalKey::Code(KeyCode::KeyW),
            ElementState::Pressed,
            false,
            egui::Modifiers::default(),
        ),
        (
            "Command-Q",
            "q",
            PhysicalKey::Code(KeyCode::KeyQ),
            ElementState::Pressed,
            false,
            command_modifiers(),
        ),
    ];
    for (label, logical, physical, state, repeat, modifiers) in rows {
        assert!(
            !is_close_shortcut(
                &content,
                &character_key(logical),
                physical,
                state,
                repeat,
                modifiers,
            ),
            "{label} must not close the window"
        );
    }
}

#[test]
fn test_close_shortcut_follows_the_logical_key() {
    let content = WindowContent::Editor(Box::new(editor_state(40, 30)));
    let rows = [
        ("AZERTY Z", "z", KeyCode::KeyW, false),
        ("AZERTY W", "w", KeyCode::KeyZ, true),
        ("Russian ц", "ц", KeyCode::KeyW, true),
        ("US W", "w", KeyCode::KeyW, true),
    ];
    for (label, logical, physical, expected) in rows {
        let close = is_close_shortcut(
            &content,
            &character_key(logical),
            PhysicalKey::Code(physical),
            ElementState::Pressed,
            false,
            command_modifiers(),
        );
        if expected {
            assert!(
                close,
                "{label}: logical {logical:?} on {physical:?} must close"
            );
        } else {
            assert!(
                !close,
                "{label}: logical {logical:?} on {physical:?} must not close"
            );
        }
    }
}

#[test]
fn test_command_w_preserves_armed_preferences_recorder() {
    for (label, tab, pending_overwrite) in [
        ("the general tab", PrefsTab::GeneralHotkeys, None),
        ("the SFTP tab", PrefsTab::Sftp, None),
        (
            "an overwrite prompt",
            PrefsTab::GeneralHotkeys,
            Some(ConfigOverwritePrompt::Repaired),
        ),
    ] {
        let mut state = prefs_state();
        state.recording = Some(ShortcutKind::CaptureArea);
        state.active_tab = tab;
        state.pending_overwrite = pending_overwrite;
        let content = WindowContent::Preferences(Box::new(state));
        assert!(
            !is_close_shortcut(
                &content,
                &character_key("w"),
                PhysicalKey::Code(KeyCode::KeyW),
                ElementState::Pressed,
                false,
                command_modifiers(),
            ),
            "Command-W must not close the window on {label}"
        );
    }
}

#[test]
fn test_focus_loss_releases_queued_command_keys() {
    let ctx = egui::Context::default();
    crate::editor_ui::configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut content = WindowContent::Preferences(Box::new(prefs_state()));

    arm_area(&ctx, &mut content);
    let (consumed, events, mut queued) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyQ),
        ElementState::Pressed,
        false,
        command_modifiers(),
        Vec::new(),
    );
    assert!(consumed);
    assert_eq!(queued, vec![KeyCode::KeyQ]);
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(capture_area_spec(&content), "⌘Q");

    let mut input = egui::RawInput {
        modifiers: command_modifiers(),
        ..Default::default()
    };
    release_command_keys_on_focus_loss(&mut content, &mut input, &mut queued);
    assert!(queued.is_empty(), "a focus loss must clear the pending set");
    assert_eq!(
        input.events,
        vec![egui::Event::Key {
            key: egui::Key::Q,
            physical_key: Some(egui::Key::Q),
            pressed: false,
            repeat: false,
            modifiers: command_modifiers(),
        }],
        "a focus loss must release every pending press"
    );
    assert_eq!(recording_kind(&content), None);
    let _ = crate::test_support::run_frame(&ctx, input.events, |ctx| {
        draw_prefs_content(ctx, &mut content)
    });

    let action = crate::test_support::click_widget(&ctx, "record_fullscreen", |ctx| {
        draw_prefs_content(ctx, &mut content)
    });
    assert_eq!(action, PrefsAction::None);
    assert_eq!(
        recording_kind(&content),
        Some(ShortcutKind::CaptureFullscreen)
    );
    let (consumed, events, _) = recorded_command_events_with_history(
        &content,
        PhysicalKey::Code(KeyCode::KeyQ),
        ElementState::Pressed,
        false,
        command_modifiers(),
        Vec::new(),
    );
    assert!(consumed);
    let _ =
        crate::test_support::run_frame(&ctx, events, |ctx| draw_prefs_content(ctx, &mut content));
    assert_eq!(
        capture_fullscreen_spec(&content),
        "⌘Q",
        "a press after the focus-loss release must record instead of repeating"
    );
}

#[test]
fn test_queue_editor_paste_claims_command_v_outside_text_fields() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the context starts");
    let content = WindowContent::Editor(Box::new(editor_state(40, 30)));

    let mut input = egui::RawInput::default();
    let claimed = queue_editor_paste(
        &content,
        &ctx,
        PasteKey {
            logical: &Key::Character("v".into()),
            physical: PhysicalKey::Code(KeyCode::KeyV),
            state: ElementState::Pressed,
            repeat: false,
            modifiers: command_modifiers(),
        },
        &mut input,
    );
    assert!(claimed, "an editor claims Command-V outside a text field");
    assert!(matches!(
        input.events.as_slice(),
        [egui::Event::Key {
            key: egui::Key::V,
            pressed: true,
            repeat: false,
            ..
        }]
    ));

    let mut input = egui::RawInput::default();
    assert!(
        !queue_editor_paste(
            &content,
            &ctx,
            PasteKey {
                logical: &Key::Character("v".into()),
                physical: PhysicalKey::Code(KeyCode::KeyV),
                state: ElementState::Pressed,
                repeat: false,
                modifiers: egui::Modifiers::default(),
            },
            &mut input,
        ),
        "a plain v is not a paste"
    );
    assert!(input.events.is_empty());

    let preferences = WindowContent::Preferences(Box::new(prefs_state()));
    let mut input = egui::RawInput::default();
    assert!(
        !queue_editor_paste(
            &preferences,
            &ctx,
            PasteKey {
                logical: &Key::Character("v".into()),
                physical: PhysicalKey::Code(KeyCode::KeyV),
                state: ElementState::Pressed,
                repeat: false,
                modifiers: command_modifiers(),
            },
            &mut input,
        ),
        "a Preferences window does not claim the paste"
    );
}

#[test]
fn test_queue_editor_paste_uses_the_physical_key_only_without_a_logical_letter() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the context starts");
    let content = WindowContent::Editor(Box::new(editor_state(40, 30)));

    let mut input = egui::RawInput::default();
    let dvorak = queue_editor_paste(
        &content,
        &ctx,
        PasteKey {
            logical: &Key::Character("k".into()),
            physical: PhysicalKey::Code(KeyCode::KeyV),
            state: ElementState::Pressed,
            repeat: false,
            modifiers: command_modifiers(),
        },
        &mut input,
    );
    assert!(
        !dvorak,
        "a layout that maps the physical V key to another letter must not paste"
    );
    assert!(input.events.is_empty());

    let mut input = egui::RawInput::default();
    let cyrillic = queue_editor_paste(
        &content,
        &ctx,
        PasteKey {
            logical: &Key::Character("в".into()),
            physical: PhysicalKey::Code(KeyCode::KeyV),
            state: ElementState::Pressed,
            repeat: false,
            modifiers: command_modifiers(),
        },
        &mut input,
    );
    assert!(
        cyrillic,
        "a Cyrillic layout falls back to the physical V key"
    );
    assert_eq!(input.events.len(), 1);
}

#[test]
fn test_queue_editor_paste_yields_to_a_focused_text_field() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the context starts");
    let mut content = WindowContent::Editor(Box::new(editor_state(200, 150)));
    let WindowContent::Editor(state) = &mut content else {
        panic!("the content is an editor");
    };
    state.active_tool = ToolKind::Text;
    state.active_draft = Some(ActiveDraft::Text(TextDraft {
        placement: TextPlacement::Label {
            position: [20.0, 20.0],
            rotation_radians: 0.0,
        },
        content: String::new(),
        editing: None,
        field_needs_reset: true,
    }));
    run_window_frame(&ctx, &mut content, Vec::new());
    ctx.memory_mut(|memory| memory.request_focus(egui::Id::new("minisnap_inline_text")));
    run_window_frame(&ctx, &mut content, Vec::new());
    assert!(ctx.wants_keyboard_input());

    let mut input = egui::RawInput::default();
    assert!(
        !queue_editor_paste(
            &content,
            &ctx,
            PasteKey {
                logical: &Key::Character("v".into()),
                physical: PhysicalKey::Code(KeyCode::KeyV),
                state: ElementState::Pressed,
                repeat: false,
                modifiers: command_modifiers(),
            },
            &mut input,
        ),
        "a focused text field keeps the paste"
    );
    assert!(input.events.is_empty());
}

#[test]
fn test_queue_editor_paste_claims_with_a_non_text_control_focused() {
    let ctx = create_egui_context(ThemeSetting::System).expect("the context starts");
    let mut content = WindowContent::Editor(Box::new(editor_state(200, 150)));
    run_window_frame(&ctx, &mut content, Vec::new());
    let id = crate::test_support::widget_id("tool_select").expect("the Select tool is recorded");
    ctx.memory_mut(|memory| memory.request_focus(id));
    assert!(
        !crate::editor_ui::editor_text_field_has_focus(&ctx),
        "a toolbar button is not an editor text field"
    );

    let mut input = egui::RawInput::default();
    assert!(
        queue_editor_paste(
            &content,
            &ctx,
            PasteKey {
                logical: &Key::Character("v".into()),
                physical: PhysicalKey::Code(KeyCode::KeyV),
                state: ElementState::Pressed,
                repeat: false,
                modifiers: command_modifiers(),
            },
            &mut input,
        ),
        "a focused toolbar button must not block the canvas paste"
    );
    assert_eq!(input.events.len(), 1);
}
