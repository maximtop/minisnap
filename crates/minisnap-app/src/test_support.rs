//! Helpers for headless tests that drive egui widgets without a window.

use std::cell::RefCell;
use std::collections::HashMap;

use egui::epaint::ClippedShape;
use egui::{Pos2, Rect, Shape};

/// Screen rectangle used by the headless frames.
pub const HEADLESS_SCREEN: [f32; 2] = [900.0, 700.0];

thread_local! {
    static WIDGET_RECTS: RefCell<HashMap<&'static str, Rect>> = RefCell::new(HashMap::new());
    static WIDGET_ENABLED: RefCell<HashMap<&'static str, bool>> = RefCell::new(HashMap::new());
    static WIDGET_IDS: RefCell<HashMap<&'static str, egui::Id>> = RefCell::new(HashMap::new());
}

/// Remember where a labelled widget was drawn so a test can click it.
pub fn record_widget_rect(key: &'static str, rect: Rect) {
    WIDGET_RECTS.with(|rects| {
        rects.borrow_mut().insert(key, rect);
    });
}

/// Remember whether a widget was drawn enabled so a test can assert on it.
pub fn record_widget_enabled(key: &'static str, enabled: bool) {
    WIDGET_ENABLED.with(|states| {
        states.borrow_mut().insert(key, enabled);
    });
}

/// Remember a widget's rectangle, enabled state, and id from the last frame.
pub fn record_widget(key: &'static str, response: &egui::Response) {
    record_widget_rect(key, response.rect);
    record_widget_enabled(key, response.enabled());
    WIDGET_IDS.with(|ids| {
        ids.borrow_mut().insert(key, response.id);
    });
}

/// Rectangle of a widget recorded during the last frame.
pub fn widget_rect(key: &str) -> Option<Rect> {
    WIDGET_RECTS.with(|rects| rects.borrow().get(key).copied())
}

/// Whether a widget was enabled in the last frame, if it was recorded.
pub fn widget_enabled(key: &str) -> Option<bool> {
    WIDGET_ENABLED.with(|states| states.borrow().get(key).copied())
}

/// egui id of a widget recorded during the last frame.
pub fn widget_id(key: &str) -> Option<egui::Id> {
    WIDGET_IDS.with(|ids| ids.borrow().get(key).copied())
}

fn reset_widget_rects() {
    WIDGET_RECTS.with(|rects| rects.borrow_mut().clear());
    WIDGET_ENABLED.with(|states| states.borrow_mut().clear());
    WIDGET_IDS.with(|ids| ids.borrow_mut().clear());
}

/// One pointer button event at `position`.
pub(crate) fn pointer_button(
    position: Pos2,
    button: egui::PointerButton,
    pressed: bool,
) -> egui::Event {
    egui::Event::PointerButton {
        pos: position,
        button,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

/// Run one headless frame and return what the drawing closure produced.
pub fn run_frame<R>(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context) -> R,
) -> R {
    run_frame_with_screen(ctx, HEADLESS_SCREEN, events, draw)
}

/// Raw input for a headless frame at `screen`.
fn headless_input(screen: [f32; 2], events: Vec<egui::Event>) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(Rect::from_min_size(
            Pos2::ZERO,
            egui::vec2(screen[0], screen[1]),
        )),
        events,
        focused: true,
        ..Default::default()
    }
}

/// Run one frame with the given input and return what the drawing closure
/// produced together with the frame output.
fn run_frame_with_input<R>(
    ctx: &egui::Context,
    input: egui::RawInput,
    mut draw: impl FnMut(&egui::Context) -> R,
) -> (R, egui::FullOutput) {
    reset_widget_rects();

    let mut result = None;
    let output = ctx.run(input, |ctx| {
        result = Some(draw(ctx));
    });

    (result.expect("the frame ran to completion"), output)
}

/// Run one headless frame at a caller-chosen screen size and return what
/// the drawing closure produced.
pub fn run_frame_with_screen<R>(
    ctx: &egui::Context,
    screen: [f32; 2],
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context) -> R,
) -> R {
    run_frame_with_input(ctx, headless_input(screen, events), draw).0
}

/// Run one headless frame and report the platform output it produced.
///
/// A selectable label emits [`egui::OutputCommand::CopyText`] at the end of
/// the pass, so its copy is only visible after `Context::run` returns.
pub fn run_frame_with_platform_output<R>(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context) -> R,
) -> (R, egui::PlatformOutput) {
    let (result, output) = run_frame_with_input(ctx, headless_input(HEADLESS_SCREEN, events), draw);
    (result, output.platform_output)
}

/// Run one headless frame with a given texture limit and return what the draw
/// closure produced together with the frame output.
pub fn frame_output<R>(
    ctx: &egui::Context,
    max_texture_side: usize,
    draw: impl FnMut(&egui::Context) -> R,
) -> (R, egui::FullOutput) {
    let mut input = headless_input(HEADLESS_SCREEN, Vec::new());
    input.max_texture_side = Some(max_texture_side);
    run_frame_with_input(ctx, input, draw)
}

/// Lay out the widgets, then press and release the primary button on one of them.
pub fn click_widget<R>(ctx: &egui::Context, key: &str, draw: impl FnMut(&egui::Context) -> R) -> R {
    click_widget_with_screen(ctx, HEADLESS_SCREEN, key, draw)
}

/// Lay out the widgets at one screen size, then press and release the primary
/// button on one of them.
pub fn click_widget_with_screen<R>(
    ctx: &egui::Context,
    screen: [f32; 2],
    key: &str,
    mut draw: impl FnMut(&egui::Context) -> R,
) -> R {
    run_frame_with_screen(ctx, screen, Vec::new(), &mut draw);

    let rect = widget_rect(key).unwrap_or_else(|| panic!("no widget named `{key}` was drawn"));
    let center = rect.center();

    run_frame_with_screen(
        ctx,
        screen,
        vec![
            egui::Event::PointerMoved(center),
            pointer_button(center, egui::PointerButton::Primary, true),
        ],
        &mut draw,
    );

    run_frame_with_screen(
        ctx,
        screen,
        vec![pointer_button(center, egui::PointerButton::Primary, false)],
        &mut draw,
    )
}

/// Run one frame with a pressed key.
pub fn press_key<R>(
    ctx: &egui::Context,
    key: egui::Key,
    draw: impl FnMut(&egui::Context) -> R,
) -> R {
    run_frame(
        ctx,
        vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }],
        draw,
    )
}

/// Text drawn during one frame, in painting order.
pub fn frame_texts(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context),
) -> Vec<String> {
    frame_texts_with_screen(ctx, HEADLESS_SCREEN, events, draw)
}

/// Text drawn during one frame at a caller-chosen screen size.
pub fn frame_texts_with_screen(
    ctx: &egui::Context,
    screen: [f32; 2],
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context),
) -> Vec<String> {
    let (_, output) = run_frame_with_input(ctx, headless_input(screen, events), draw);

    let mut texts = Vec::new();
    collect_shape_texts(&output.shapes, &mut texts);
    texts
}

/// Shapes painted during one frame, in painting order.
pub fn frame_shapes(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context),
) -> Vec<Shape> {
    frame_shapes_with_screen(ctx, HEADLESS_SCREEN, events, draw)
}

/// Shapes painted during one frame at a caller-chosen screen size.
pub fn frame_shapes_with_screen(
    ctx: &egui::Context,
    screen: [f32; 2],
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context),
) -> Vec<Shape> {
    let (_, output) = run_frame_with_input(ctx, headless_input(screen, events), draw);

    output
        .shapes
        .into_iter()
        .map(|clipped| clipped.shape)
        .collect()
}

/// The icon whose texture is painted inside `area` during one frame.
///
/// Run [`crate::icons::install`] on `ctx` before the frame, as the app does at
/// startup.
pub fn painted_icon(
    ctx: &egui::Context,
    shapes: &[Shape],
    area: Rect,
) -> Option<crate::icons::Icon> {
    let texture = mesh_texture_inside(shapes, area)?;
    crate::icons::Icon::ALL
        .into_iter()
        .find(|icon| crate::icons::installed_texture_id(ctx, *icon) == Some(texture))
}

/// Texture of the first mesh whose vertices all lie inside `area`.
fn mesh_texture_inside(shapes: &[Shape], area: Rect) -> Option<egui::TextureId> {
    fn walk(shape: &Shape, area: Rect) -> Option<egui::TextureId> {
        match shape {
            Shape::Mesh(mesh) => {
                let mut bounds = Rect::NOTHING;
                for vertex in &mesh.vertices {
                    bounds.extend_with(vertex.pos);
                }
                area.contains_rect(bounds).then_some(mesh.texture_id)
            }
            Shape::Vec(children) => children.iter().find_map(|child| walk(child, area)),
            _ => None,
        }
    }

    shapes.iter().find_map(|shape| walk(shape, area))
}

/// The first text shape in paint order whose galley satisfies `predicate`.
pub fn find_text_shape(
    shapes: &[Shape],
    predicate: impl Fn(&egui::epaint::TextShape) -> bool,
) -> Option<&egui::epaint::TextShape> {
    fn walk<'a>(
        shapes: &'a [Shape],
        predicate: &dyn Fn(&egui::epaint::TextShape) -> bool,
    ) -> Option<&'a egui::epaint::TextShape> {
        for shape in shapes {
            match shape {
                Shape::Text(text) if predicate(text) => return Some(text),
                Shape::Vec(children) => {
                    if let Some(found) = walk(children, predicate) {
                        return Some(found);
                    }
                }
                _ => {}
            }
        }
        None
    }

    walk(shapes, &predicate)
}

/// Every color painted into the row meshes of one text shape's galley.
pub fn text_vertex_colors(text: &egui::epaint::TextShape) -> Vec<egui::Color32> {
    text.galley
        .rows
        .iter()
        .flat_map(|row| row.visuals.mesh.vertices.iter().map(|vertex| vertex.color))
        .collect()
}

/// Run one headless frame with no input and report the repaint delay the root
/// viewport asked for.
pub fn frame_repaint_delay(
    ctx: &egui::Context,
    draw: impl FnMut(&egui::Context),
) -> std::time::Duration {
    let (_, output) = run_frame_with_input(ctx, headless_input(HEADLESS_SCREEN, Vec::new()), draw);

    output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|viewport| viewport.repaint_delay)
        .unwrap_or_default()
}

/// Viewport commands the root viewport asked for during one frame.
pub fn frame_viewport_commands(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context),
) -> Vec<egui::ViewportCommand> {
    frame_viewport_commands_with_screen(ctx, HEADLESS_SCREEN, events, draw)
}

/// Viewport commands the root viewport asked for during one frame at a
/// caller-chosen screen size.
pub fn frame_viewport_commands_with_screen(
    ctx: &egui::Context,
    screen: [f32; 2],
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context),
) -> Vec<egui::ViewportCommand> {
    let (_, output) = run_frame_with_input(ctx, headless_input(screen, events), draw);

    output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .map(|viewport| viewport.commands.clone())
        .unwrap_or_default()
}

/// Clip rectangles of the vector shapes (lines and paths) drawn during one frame.
pub fn frame_vector_clip_rects(
    ctx: &egui::Context,
    events: Vec<egui::Event>,
    draw: impl FnMut(&egui::Context),
) -> Vec<Rect> {
    let (_, output) = run_frame_with_input(ctx, headless_input(HEADLESS_SCREEN, events), draw);

    output
        .shapes
        .iter()
        .filter(|clipped| matches!(clipped.shape, Shape::LineSegment { .. } | Shape::Path(_)))
        .map(|clipped| clipped.clip_rect)
        .collect()
}

fn collect_shape_texts(shapes: &[ClippedShape], texts: &mut Vec<String>) {
    for clipped in shapes {
        collect_texts(&clipped.shape, texts);
    }
}

fn collect_texts(shape: &Shape, texts: &mut Vec<String>) {
    match shape {
        Shape::Text(text) => texts.push(text.galley.text().to_string()),
        Shape::Vec(shapes) => {
            for shape in shapes {
                collect_texts(shape, texts);
            }
        }
        _ => {}
    }
}
