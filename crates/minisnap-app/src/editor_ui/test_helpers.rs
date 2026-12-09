use egui::{Pos2, Rect, Shape, Vec2};
use image::{Rgba, RgbaImage};
use minisnap_core::config::UploadDestination;
use minisnap_core::document::{Annotation, CropRect, ImageDocument};
use minisnap_core::render::measure_text_box;

use crate::editor_state::{
    ActiveDraft, COLOR_SWATCHES, CropDraft, CropDrag, EditorState, ViewportTransform,
};

use super::fonts::configure_egui_fonts;
use crate::document_texture::EditorTextures;

use super::{EditorAction, draw_editor_ui};

pub(super) fn test_state(width: u32, height: u32) -> EditorState {
    let image = RgbaImage::from_pixel(width, height, Rgba([20, 40, 60, 255]));
    EditorState::new(ImageDocument::new(image), Default::default())
}

pub(super) fn command_modifiers() -> egui::Modifiers {
    egui::Modifiers {
        command: true,
        mac_cmd: true,
        ..Default::default()
    }
}

pub(super) fn key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

pub(super) fn pointer_button(position: egui::Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: position,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

pub(super) fn run_frame(
    ctx: &egui::Context,
    state: &mut EditorState,
    events: Vec<egui::Event>,
) -> EditorAction {
    run_frame_with_modifiers(ctx, state, events, egui::Modifiers::default())
}

pub(super) fn run_frame_with_modifiers(
    ctx: &egui::Context,
    state: &mut EditorState,
    events: Vec<egui::Event>,
    modifiers: egui::Modifiers,
) -> EditorAction {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 700.0),
        )),
        events,
        modifiers,
        focused: true,
        ..Default::default()
    };

    let mut action = EditorAction::None;
    let _ = ctx.run(input, |ctx| {
        action = draw_editor_ui(
            ctx,
            state,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            2.0,
            UploadDestination::Sftp,
        );
    });
    action
}

/// Run one editor frame at an explicit egui time, for click-timing tests.
pub(super) fn run_frame_at_time(
    ctx: &egui::Context,
    state: &mut EditorState,
    time: f64,
    events: Vec<egui::Event>,
) -> EditorAction {
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(
                crate::test_support::HEADLESS_SCREEN[0],
                crate::test_support::HEADLESS_SCREEN[1],
            ),
        )),
        time: Some(time),
        events,
        focused: true,
        ..Default::default()
    };

    let mut action = EditorAction::None;
    let _ = ctx.run(input, |ctx| {
        action = draw_editor_ui(
            ctx,
            state,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            2.0,
            UploadDestination::Sftp,
        );
    });
    action
}

pub(super) fn swatch_ink(name: &str) -> [u8; 4] {
    COLOR_SWATCHES
        .iter()
        .find(|(swatch, _)| *swatch == name)
        .map(|(_, color)| *color)
        .expect("the swatch exists")
}

/// Every text shape painted during one frame, including nested vectors.
pub(super) fn text_shapes(shapes: Vec<Shape>) -> Vec<egui::epaint::TextShape> {
    let mut texts = Vec::new();
    for shape in shapes {
        match shape {
            Shape::Text(text) => texts.push(text),
            Shape::Vec(inner) => texts.extend(text_shapes(inner)),
            _ => {}
        }
    }
    texts
}

/// Start an annotation drag from the canvas centre and leave the button down.
pub(super) fn start_canvas_drag(
    ctx: &egui::Context,
    state: &mut EditorState,
    delta: Vec2,
) -> egui::Pos2 {
    run_frame(ctx, state, Vec::new());
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let start = canvas.center();
    let end = start + delta;
    run_frame(
        ctx,
        state,
        vec![
            egui::Event::PointerMoved(start),
            pointer_button(start, true),
        ],
    );
    run_frame(ctx, state, vec![egui::Event::PointerMoved(end)]);
    end
}

/// Focus a resize text field and replace all of its text.
pub(super) fn replace_resize_field(
    ctx: &egui::Context,
    id: egui::Id,
    text: &str,
    mut draw: impl FnMut(&egui::Context) -> EditorAction,
) {
    ctx.memory_mut(|memory| memory.request_focus(id));
    crate::test_support::run_frame(ctx, Vec::new(), &mut draw);
    crate::test_support::run_frame(
        ctx,
        vec![key_event(egui::Key::A, command_modifiers())],
        &mut draw,
    );
    crate::test_support::run_frame(ctx, vec![egui::Event::Text(text.to_string())], &mut draw);
}

pub(super) fn rect_shapes(shapes: &[Shape]) -> Vec<&egui::epaint::RectShape> {
    let mut rects = Vec::new();
    for shape in shapes {
        match shape {
            Shape::Rect(rect) => rects.push(rect),
            Shape::Vec(inner) => rects.extend(rect_shapes(inner)),
            _ => {}
        }
    }
    rects
}

/// Draw a whole editor frame with the test texture and scale factor.
pub(super) fn draw_editor_frame(ctx: &egui::Context, state: &mut EditorState) -> EditorAction {
    draw_editor_ui(
        ctx,
        state,
        &EditorTextures::placeholder(egui::TextureId::Managed(0)),
        2.0,
        UploadDestination::Sftp,
    )
}

pub(super) fn assert_points_close_with_context(actual: Pos2, expected: Pos2, context: &str) {
    assert!(
        (actual.x - expected.x).abs() < 0.01 && (actual.y - expected.y).abs() < 0.01,
        "{context}expected {expected:?}, got {actual:?}"
    );
}

pub(super) fn flatten_shapes(shapes: &[Shape], out: &mut Vec<Shape>) {
    for shape in shapes {
        if let Shape::Vec(inner) = shape {
            flatten_shapes(inner, out);
        } else {
            out.push(shape.clone());
        }
    }
}

pub(super) fn image_screen_rect(transform: &ViewportTransform) -> Rect {
    let size = transform.logical_image_size();
    Rect::from_min_size(
        Pos2::new(transform.origin[0], transform.origin[1]),
        egui::vec2(size[0], size[1]),
    )
}

pub(super) fn editor_context() -> egui::Context {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    ctx
}

pub(super) fn run_editor(ctx: &egui::Context, state: &mut EditorState, events: Vec<egui::Event>) {
    crate::test_support::run_frame(ctx, events, |ctx| {
        let _ = draw_editor_frame(ctx, state);
    });
}

/// Run one editor frame and report the cursor icon it asked for.
pub(super) fn run_editor_cursor(
    ctx: &egui::Context,
    state: &mut EditorState,
    events: Vec<egui::Event>,
) -> egui::CursorIcon {
    let mut cursor = egui::CursorIcon::Default;
    crate::test_support::run_frame_with_screen(
        ctx,
        crate::test_support::HEADLESS_SCREEN,
        events,
        |ctx| {
            let _ = draw_editor_frame(ctx, state);
            ctx.output(|output| cursor = output.cursor_icon);
        },
    );
    cursor
}

/// The crop gesture of the active draft, if one is in flight.
pub(super) fn crop_gesture(state: &EditorState) -> Option<CropDrag> {
    match &state.active_draft {
        Some(ActiveDraft::Crop { drag, .. }) => *drag,
        _ => None,
    }
}

/// The Crop tool with an existing selection, after the strip has settled.
pub(super) fn crop_setup(
    crop: CropRect,
    zoom: f32,
) -> (egui::Context, EditorState, ViewportTransform, Rect) {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    crate::test_support::click_widget(&ctx, "tool_crop", |ctx| draw_editor_frame(ctx, &mut state));
    state.zoom = zoom;
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [crop.x as f32, crop.y as f32],
            current: [(crop.x + crop.width) as f32, (crop.y + crop.height) as f32],
        },
        drag: None,
    });
    // The strip's area needs a few frames to settle and pick its placement.
    run_editor(&ctx, &mut state, Vec::new());
    run_editor(&ctx, &mut state, Vec::new());
    run_editor(&ctx, &mut state, Vec::new());

    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let transform = ViewportTransform::new(
        [canvas.min.x, canvas.min.y],
        [canvas.width(), canvas.height()],
        [200, 150],
        state.zoom,
        state.pan,
        2.0,
    );
    (ctx, state, transform, canvas)
}

pub(super) fn test_arrow(
    start: [f32; 2],
    end: [f32; 2],
    color: [u8; 4],
    stroke_width: f32,
) -> Annotation {
    Annotation::Arrow {
        start,
        end,
        color,
        stroke_width,
    }
}

pub(super) fn add_test_arrow(state: &mut EditorState, annotation: Annotation) {
    state.document.annotations.push(annotation);
}

pub(super) fn settled_canvas_transform(
    ctx: &egui::Context,
    state: &mut EditorState,
) -> ViewportTransform {
    run_frame(ctx, state, Vec::new());
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    ViewportTransform::new(
        [canvas.min.x, canvas.min.y],
        [canvas.width(), canvas.height()],
        [state.document.width(), state.document.height()],
        state.zoom,
        state.pan,
        2.0,
    )
}

pub(super) fn click_canvas_at(ctx: &egui::Context, state: &mut EditorState, position: egui::Pos2) {
    run_frame(ctx, state, vec![egui::Event::PointerMoved(position)]);
    run_frame(ctx, state, vec![pointer_button(position, true)]);
    run_frame(ctx, state, vec![pointer_button(position, false)]);
}

pub(super) fn click_size_slider_at(ctx: &egui::Context, state: &mut EditorState, x: f32) {
    run_frame(ctx, state, Vec::new());
    let rect = crate::test_support::widget_rect("size_slider").expect("the slider is recorded");
    let target = egui::pos2(x, rect.center().y);
    run_frame(ctx, state, vec![egui::Event::PointerMoved(target)]);
    run_frame(ctx, state, vec![pointer_button(target, true)]);
    run_frame(ctx, state, vec![pointer_button(target, false)]);
}

pub(super) fn test_text(position: [f32; 2], content: &str, rotation_radians: f32) -> Annotation {
    Annotation::Text {
        position,
        content: content.to_string(),
        color: [33, 33, 33, 255],
        font_size: 24.0,
        rotation_radians,
    }
}

pub(super) fn add_test_text(state: &mut EditorState, annotation: Annotation) {
    state.document.annotations.push(annotation);
}

pub(super) fn text_centre(annotation: &Annotation) -> [f32; 2] {
    let Annotation::Text {
        position,
        content,
        font_size,
        ..
    } = annotation
    else {
        panic!("expected a text annotation");
    };
    let text_box = measure_text_box(content, *font_size).expect("the bundled font loads");
    [
        position[0] + text_box.centre[0],
        position[1] + text_box.centre[1],
    ]
}

pub(super) fn annotation_position(annotation: &Annotation) -> [f32; 2] {
    match annotation {
        Annotation::Text { position, .. } => *position,
        other => panic!("expected text, got {other:?}"),
    }
}
