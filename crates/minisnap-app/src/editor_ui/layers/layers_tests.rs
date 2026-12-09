use image::{Rgba, RgbaImage};

use super::super::test_helpers::{
    command_modifiers, draw_editor_frame, editor_context, key_event, run_frame, test_state,
};
use crate::editor_state::{SelectedItem, ToolKind};
use crate::test_support::{click_widget, find_text_shape, frame_shapes, frame_texts};

fn pasted_layer() -> RgbaImage {
    RgbaImage::from_pixel(20, 10, Rgba([200, 10, 10, 255]))
}

/// A primary or secondary button event at `position`.
fn button_event(position: egui::Pos2, button: egui::PointerButton, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos: position,
        button,
        pressed,
        modifiers: egui::Modifiers::default(),
    }
}

/// A release of an unmodified key.
fn key_release(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: false,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    }
}

#[test]
fn test_layers_panel_hidden_for_one_layer_and_opens_for_two() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    run_frame(&ctx, &mut state, Vec::new());
    assert!(
        crate::test_support::widget_rect("layers_toggle").is_none(),
        "one layer hides the toolbar toggle"
    );
    assert!(
        crate::test_support::widget_rect("layers_close").is_none(),
        "one layer hides the panel"
    );

    state
        .paste_clipboard_image(pasted_layer())
        .expect("the layer is pasted");
    run_frame(&ctx, &mut state, Vec::new());
    assert!(
        crate::test_support::widget_rect("layers_toggle").is_some(),
        "two layers show the toolbar toggle"
    );
    assert!(
        crate::test_support::widget_rect("layers_close").is_some(),
        "two layers open the panel"
    );
}

#[test]
fn test_layers_panel_renders_top_to_bottom_and_disables_last_visible() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state
        .paste_clipboard_image(pasted_layer())
        .expect("the layer is pasted");
    run_frame(&ctx, &mut state, Vec::new());

    let top_row = crate::test_support::widget_rect("layer_row_0").expect("the top row is drawn");
    let bottom_row =
        crate::test_support::widget_rect("layer_row_1").expect("the bottom row is drawn");
    assert!(
        top_row.top() < bottom_row.top(),
        "the panel lists the top layer first"
    );
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(texts.iter().any(|text| text.contains("Image 2")));
    assert!(texts.iter().any(|text| text.contains("Image 1")));

    let top = state.document.layers()[1].id;
    state
        .toggle_layer_visibility(top)
        .expect("the top layer hides");
    run_frame(&ctx, &mut state, Vec::new());
    assert_eq!(
        crate::test_support::widget_enabled("layer_eye_1"),
        Some(false),
        "the eye of the last visible layer is disabled"
    );
    assert_eq!(
        crate::test_support::widget_enabled("layer_delete_1"),
        Some(false),
        "the delete of the last visible layer is disabled"
    );
    assert_eq!(
        crate::test_support::widget_enabled("layer_delete_0"),
        Some(true),
        "a hidden layer stays deletable"
    );
    let visible_before = state.document.visible_layer_count();
    click_widget(&ctx, "layer_eye_1", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(
        state.document.visible_layer_count(),
        visible_before,
        "the disabled eye changes nothing"
    );
}

#[test]
fn test_layers_panel_actions_select_toggle_and_delete() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state
        .paste_clipboard_image(pasted_layer())
        .expect("the layer is pasted");
    let base = state.document.layers()[0].id;
    let top = state.document.layers()[1].id;

    click_widget(&ctx, "layer_row_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(state.selection, Some(SelectedItem::Layer(top)));
    assert_eq!(state.active_tool, ToolKind::Select);

    click_widget(&ctx, "layer_eye_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        !state
            .document
            .layer_by_id(top)
            .expect("the layer stays")
            .visible,
        "the eye hides the layer"
    );
    click_widget(&ctx, "layer_eye_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        state
            .document
            .layer_by_id(top)
            .expect("the layer stays")
            .visible,
        "the eye shows the layer again"
    );

    click_widget(&ctx, "layer_row_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    click_widget(&ctx, "layer_delete_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(state.document.layers().len(), 1);
    assert_eq!(state.document.layers()[0].id, base);
    assert!(!state.layers_panel_open, "one layer hides the panel again");
}

/// Two layers whose size lines differ in width, with the panel open.
fn two_layer_frame() -> (egui::Context, crate::editor_state::EditorState) {
    let ctx = editor_context();
    let mut state = test_state(1600, 1200);
    state
        .paste_clipboard_image(pasted_layer())
        .expect("the layer is pasted");
    run_frame(&ctx, &mut state, Vec::new());
    (ctx, state)
}

fn rect_of(key: &str) -> egui::Rect {
    crate::test_support::widget_rect(key).expect("the widget is drawn")
}

#[test]
fn test_layer_rows_keep_buttons_in_columns_whatever_the_text_width() {
    let (_ctx, _state) = two_layer_frame();

    assert_eq!(
        rect_of("layer_eye_0").x_range(),
        rect_of("layer_eye_1").x_range(),
        "the eye buttons form one column"
    );
    assert_eq!(
        rect_of("layer_delete_0").x_range(),
        rect_of("layer_delete_1").x_range(),
        "the delete buttons form one column"
    );
}

#[test]
fn test_layers_close_button_lines_up_with_the_delete_column() {
    let (_ctx, _state) = two_layer_frame();

    assert_eq!(
        rect_of("layers_close").x_range(),
        rect_of("layer_delete_0").x_range(),
        "the close button sits over the delete column"
    );
}

#[test]
fn test_layers_header_count_shares_the_title_baseline() {
    let (ctx, mut state) = two_layer_frame();
    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let title = find_text_shape(&shapes, |text| {
        text.galley.text() == "Layers" && text.pos.y > 40.0 && text.pos.x > 600.0
    })
    .expect("the panel draws its title");
    let count = find_text_shape(&shapes, |text| {
        text.galley.text() == "2" && text.pos.y > 40.0 && text.pos.x > 600.0
    })
    .expect("the panel draws the layer count");

    let baseline = |text: &egui::epaint::TextShape| {
        text.pos.y
            + text
                .galley
                .rows
                .first()
                .and_then(|row| row.glyphs.first())
                .map_or(0.0, |glyph| glyph.pos.y)
    };
    assert!(
        (baseline(title) - baseline(count)).abs() < 0.5,
        "the count sits on the title baseline"
    );
    let font = egui::TextStyle::Body.resolve(&ctx.style());
    let cap_height = font.size * super::TITLE_CAP_HEIGHT_EM;
    let close = rect_of("layers_close");
    assert!(
        (baseline(title) - (close.center().y + cap_height / 2.0)).abs() < 0.5,
        "the title's cap-height centre sits on the close button's centre"
    );
}

#[test]
fn test_layer_row_highlight_stays_inside_the_panel_and_around_its_buttons() {
    let (_ctx, _state) = two_layer_frame();
    let row = rect_of("layer_row_0");
    let panel_right = 900.0;
    let panel_left = panel_right - super::LAYERS_PANEL_WIDTH;

    assert!(
        row.left() > panel_left && row.right() < panel_right,
        "the highlight {row:?} must not touch the panel edges"
    );
    assert!(
        row.contains_rect(rect_of("layer_delete_0")),
        "the delete button sits inside the highlight"
    );
}

#[test]
fn test_layer_row_selects_from_its_thumbnail_side() {
    let (ctx, mut state) = two_layer_frame();
    let base = state.document.layers()[0].id;
    let row = rect_of("layer_row_1");
    let thumbnail_side = egui::pos2(row.left() + 6.0, row.center().y);

    for pressed in [true, false] {
        run_frame(
            &ctx,
            &mut state,
            vec![
                egui::Event::PointerMoved(thumbnail_side),
                super::super::test_helpers::pointer_button(thumbnail_side, pressed),
            ],
        );
    }

    assert_eq!(state.selection, Some(SelectedItem::Layer(base)));
}

#[test]
fn test_layer_row_centres_its_text_on_the_row_and_keeps_it_left_of_the_buttons() {
    let (ctx, mut state) = two_layer_frame();
    let top = state.document.layers()[1].id;
    state
        .toggle_layer_visibility(top)
        .expect("the top layer hides");

    let shapes = frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let row = rect_of("layer_row_0");
    let eye = rect_of("layer_eye_0");
    let text = find_text_shape(&shapes, |text| text.galley.text().contains("Hidden"))
        .expect("the hidden row draws its text");
    let bounds = text.galley.rect.translate(text.pos.to_vec2());

    assert!(
        (bounds.center().y - row.center().y).abs() < 0.5,
        "the text {bounds:?} is centred on the row {row:?}"
    );
    assert!(
        bounds.right() <= eye.left(),
        "the longest line {bounds:?} wraps before the eye button {eye:?}"
    );
}

#[test]
fn test_layer_thumbnail_fits_its_square_by_aspect_ratio() {
    let outer = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(28.0, 28.0));

    let wide = super::row::thumbnail_fit(outer, [2, 1]);
    assert_eq!(wide.size(), egui::vec2(28.0, 14.0));
    assert_eq!(
        wide.center(),
        outer.center(),
        "the wide thumbnail is centred"
    );

    let tall = super::row::thumbnail_fit(outer, [1, 2]);
    assert_eq!(tall.size(), egui::vec2(14.0, 28.0));
    assert_eq!(
        tall.center(),
        outer.center(),
        "the tall thumbnail is centred"
    );
}

/// Drag the row recorded as `from_key` to `to`, then release.
fn drag_row(
    ctx: &egui::Context,
    state: &mut crate::editor_state::EditorState,
    from_key: &str,
    to: egui::Pos2,
) {
    run_frame(ctx, state, Vec::new());
    let from = rect_of(from_key).center();
    run_frame(
        ctx,
        state,
        vec![
            egui::Event::PointerMoved(from),
            button_event(from, egui::PointerButton::Primary, true),
        ],
    );
    run_frame(ctx, state, vec![egui::Event::PointerMoved(to)]);
    run_frame(
        ctx,
        state,
        vec![button_event(to, egui::PointerButton::Primary, false)],
    );
}

/// Secondary-click the row recorded as `row_key` to open its context menu.
fn open_row_menu(ctx: &egui::Context, state: &mut crate::editor_state::EditorState, row_key: &str) {
    run_frame(ctx, state, Vec::new());
    let pos = rect_of(row_key).center();
    run_frame(
        ctx,
        state,
        vec![
            egui::Event::PointerMoved(pos),
            button_event(pos, egui::PointerButton::Secondary, true),
        ],
    );
    run_frame(
        ctx,
        state,
        vec![button_event(pos, egui::PointerButton::Secondary, false)],
    );
    // The area's first frame is a sizing pass that draws every row disabled.
    run_frame(ctx, state, Vec::new());
}

fn three_layer_frame() -> (egui::Context, crate::editor_state::EditorState) {
    let ctx = editor_context();
    let mut state = test_state(1600, 1200);
    state
        .paste_clipboard_image(pasted_layer())
        .expect("the first layer is pasted");
    state
        .paste_clipboard_image(pasted_layer())
        .expect("the second layer is pasted");
    run_frame(&ctx, &mut state, Vec::new());
    (ctx, state)
}

#[test]
fn test_layer_drag_reorders_the_stack_and_one_undo_restores_it() {
    let (ctx, mut state) = two_layer_frame();
    let top = state.document.layers()[1].id;
    state.active_tool = ToolKind::Rectangle;
    run_frame(&ctx, &mut state, Vec::new());
    let target = rect_of("layer_row_1").center() + egui::vec2(0.0, 1.0);

    drag_row(&ctx, &mut state, "layer_row_0", target);

    assert_eq!(
        state.document.layer_index(top),
        Some(0),
        "the dragged layer lands where it was dropped"
    );
    assert_eq!(state.selection, Some(SelectedItem::Layer(top)));
    assert_eq!(
        state.active_tool,
        ToolKind::Select,
        "reordering selects the layer tool"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Z, command_modifiers())],
    );
    assert_eq!(
        state.document.layer_index(top),
        Some(1),
        "one undo restores the stack"
    );
}

#[test]
fn test_drag_release_on_an_adjacent_gap_changes_nothing() {
    let (ctx, mut state) = two_layer_frame();
    let top = state.document.layers()[1].id;
    state.document = state.document.snapshot_without_history();
    assert!(!state.document.can_undo(), "the history starts empty");

    let target = rect_of("layer_row_0").center() + egui::vec2(0.0, 10.0);
    drag_row(&ctx, &mut state, "layer_row_0", target);

    assert_eq!(
        state.document.layer_index(top),
        Some(1),
        "dropping next to the dragged row keeps the order"
    );
    assert!(!state.document.can_undo(), "the drop adds no undo step");
}

#[test]
fn test_escape_during_layer_drag_keeps_the_order() {
    let (ctx, mut state) = two_layer_frame();
    let top = state.document.layers()[1].id;
    click_widget(&ctx, "layer_row_0", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });

    run_frame(&ctx, &mut state, Vec::new());
    let from = rect_of("layer_row_0").center();
    let to = rect_of("layer_row_1").center();
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(from),
            button_event(from, egui::PointerButton::Primary, true),
        ],
    );
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(to)]);
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    run_frame(
        &ctx,
        &mut state,
        vec![button_event(to, egui::PointerButton::Primary, false)],
    );

    assert_eq!(
        state.document.layer_index(top),
        Some(1),
        "Escape cancels the drop"
    );
    assert_eq!(
        state.selection,
        Some(SelectedItem::Layer(top)),
        "Escape during the drag does not clear the selection"
    );
}

#[test]
fn test_drag_release_below_the_scrolled_list_keeps_the_order() {
    let ctx = editor_context();
    let mut state = test_state(1600, 1200);
    for _ in 0..16 {
        state
            .paste_clipboard_image(pasted_layer())
            .expect("the layer is pasted");
    }
    run_frame(&ctx, &mut state, Vec::new());
    let top = state.document.layers().last().expect("the top layer").id;
    let row = rect_of("layer_row_0");
    // Below the scroll viewport, where the clipped rows still extend.
    let footer = egui::pos2(row.center().x, 690.0);

    drag_row(&ctx, &mut state, "layer_row_0", footer);

    assert_eq!(
        state.document.layer_index(top),
        Some(16),
        "a drop outside the visible list keeps the order"
    );
}

#[test]
fn test_one_frame_layer_flick_reorders_the_stack() {
    let (ctx, mut state) = two_layer_frame();
    let top = state.document.layers()[1].id;
    run_frame(&ctx, &mut state, Vec::new());
    let from = rect_of("layer_row_0").center();
    let to = rect_of("layer_row_1").center() + egui::vec2(0.0, 1.0);

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(from),
            button_event(from, egui::PointerButton::Primary, true),
            egui::Event::PointerMoved(to),
            button_event(to, egui::PointerButton::Primary, false),
        ],
    );

    assert_eq!(
        state.document.layer_index(top),
        Some(0),
        "a flick that starts and ends in one frame reorders"
    );
}

#[test]
fn test_one_frame_flick_from_the_row_menu_keeps_the_order() {
    let (ctx, mut state) = two_layer_frame();
    let top = state.document.layers()[1].id;
    open_row_menu(&ctx, &mut state, "layer_row_0");
    state.document = state.document.snapshot_without_history();

    // The press lands on the menu, over the row it was opened from.
    let menu = rect_of("layer_menu_front");
    let from = egui::pos2(menu.left() + 10.0, menu.top() + 2.0);
    let to = rect_of("layer_row_1").center() + egui::vec2(0.0, 1.0);
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(from),
            button_event(from, egui::PointerButton::Primary, true),
            egui::Event::PointerMoved(to),
            button_event(to, egui::PointerButton::Primary, false),
        ],
    );

    assert_eq!(
        state.document.layer_index(top),
        Some(1),
        "a flick that starts on the menu must not move the row under it"
    );
    assert!(!state.document.can_undo(), "the flick adds no undo step");
}

#[test]
fn test_layer_context_menu_disables_the_edge_items() {
    let (ctx, mut state) = two_layer_frame();

    open_row_menu(&ctx, &mut state, "layer_row_0");
    assert_eq!(
        crate::test_support::widget_enabled("layer_menu_front"),
        Some(false),
        "the top layer cannot move further front"
    );
    assert_eq!(
        crate::test_support::widget_enabled("layer_menu_forward"),
        Some(false),
        "the top layer cannot move forward"
    );
    assert_eq!(
        crate::test_support::widget_enabled("layer_menu_backward"),
        Some(true)
    );
    assert_eq!(
        crate::test_support::widget_enabled("layer_menu_back"),
        Some(true)
    );

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    open_row_menu(&ctx, &mut state, "layer_row_1");
    assert_eq!(
        crate::test_support::widget_enabled("layer_menu_front"),
        Some(true)
    );
    assert_eq!(
        crate::test_support::widget_enabled("layer_menu_forward"),
        Some(true)
    );
    assert_eq!(
        crate::test_support::widget_enabled("layer_menu_backward"),
        Some(false),
        "the bottom layer cannot move backward"
    );
    assert_eq!(
        crate::test_support::widget_enabled("layer_menu_back"),
        Some(false),
        "the bottom layer cannot move further back"
    );
}

#[test]
fn test_closing_the_panel_closes_its_context_menu() {
    let (ctx, mut state) = two_layer_frame();
    open_row_menu(&ctx, &mut state, "layer_row_0");
    assert!(
        crate::test_support::widget_rect("layer_menu_front").is_some(),
        "the menu is open"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::L, egui::Modifiers::default())],
    );
    assert!(!state.layers_panel_open, "L closes the panel");
    run_frame(&ctx, &mut state, vec![key_release(egui::Key::L)]);
    run_frame(&ctx, &mut state, Vec::new());
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::L, egui::Modifiers::default())],
    );
    assert!(state.layers_panel_open, "L reopens the panel");
    let texts = frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });

    assert!(
        !texts.iter().any(|text| text == "Bring to Front"),
        "reopening the panel does not restore the old menu"
    );
}

#[test]
fn test_layer_context_menu_moves_the_layer_as_named() {
    let (ctx, mut state) = three_layer_frame();
    let mid = state.document.layers()[1].id;
    let top = state.document.layers()[2].id;

    open_row_menu(&ctx, &mut state, "layer_row_1");
    click_widget(&ctx, "layer_menu_front", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(state.document.layer_index(mid), Some(2));
    assert_eq!(state.selection, Some(SelectedItem::Layer(mid)));

    open_row_menu(&ctx, &mut state, "layer_row_1");
    click_widget(&ctx, "layer_menu_forward", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(state.document.layer_index(top), Some(2));

    open_row_menu(&ctx, &mut state, "layer_row_1");
    click_widget(&ctx, "layer_menu_backward", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(state.document.layer_index(mid), Some(0));

    open_row_menu(&ctx, &mut state, "layer_row_0");
    click_widget(&ctx, "layer_menu_back", |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert_eq!(state.document.layer_index(top), Some(0));
}
