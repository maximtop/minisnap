use super::*;

use egui::{Color32, Pos2, Rect, Shape};
use minisnap_core::config::{ThemeSetting, UploadDestination};
use minisnap_core::document::Annotation;
use minisnap_core::render::{
    callout_geometry, callout_geometry_with_layout, layout_text, rotate_about,
};

use crate::document_texture::EditorTextures;
use crate::editor_state::{
    ActiveDraft, EditorState, SelectedItem, TextDraft, TextPlacement, ToolKind, ViewportTransform,
};

use super::super::draw_editor_ui;
use super::super::fonts::configure_egui_fonts;
use super::super::test_helpers::{
    add_test_arrow, add_test_text, annotation_position, click_canvas_at, command_modifiers,
    draw_editor_frame, editor_context, flatten_shapes, key_event, pointer_button, run_frame,
    settled_canvas_transform, start_canvas_drag, swatch_ink, test_arrow, test_state, test_text,
    text_centre, text_shapes,
};

/// Run one editor frame and return its full output, with the window focus the
/// test asks for.
fn run_editor_output(
    ctx: &egui::Context,
    state: &mut EditorState,
    time: f64,
    focused: bool,
    events: Vec<egui::Event>,
) -> egui::FullOutput {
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
        focused,
        ..Default::default()
    };

    ctx.run(input, |ctx| {
        let _ = draw_editor_ui(
            ctx,
            state,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            2.0,
            UploadDestination::Sftp,
        );
    })
}

#[test]
fn test_focused_inline_text_backspace_edits_only_text() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let empty = Pos2::from(transform.image_to_screen([160.0, 120.0]));
    click_canvas_at(&ctx, &mut state, empty);
    assert!(matches!(state.active_draft, Some(ActiveDraft::Text(_))));

    state.selection = Some(SelectedItem::Annotation(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    crate::test_support::run_frame(&ctx, vec![egui::Event::Text("ab".to_string())], |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(
        &ctx,
        vec![key_event(egui::Key::Backspace, egui::Modifiers::default())],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );

    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => assert_eq!(
            draft.content, "a",
            "the focused field takes Backspace instead of the selection"
        ),
        other => panic!("expected a text draft, got {other:?}"),
    }
    assert_eq!(state.document.annotations.len(), 1, "the arrow survives");
    assert_eq!(state.selection, Some(SelectedItem::Annotation(0)));
}

#[test]
fn test_double_click_text_starts_inline_edit() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    let annotation = test_text([40.0, 50.0], "label", 0.0);
    add_test_text(&mut state, annotation.clone());
    let centre = text_centre(&annotation);
    let transform = settled_canvas_transform(&ctx, &mut state);
    let target = Pos2::from(transform.image_to_screen(centre));

    click_canvas_at(&ctx, &mut state, target);
    click_canvas_at(&ctx, &mut state, target);

    assert_eq!(
        state.selection,
        Some(SelectedItem::Annotation(0)),
        "the double click keeps the index"
    );
    assert!(
        ctx.memory(|memory| memory.has_focus(inline_text_id())),
        "the double click focuses the inline field"
    );
    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => {
            assert_eq!(draft.editing.as_ref().map(|edit| edit.index), Some(0));
            assert_eq!(draft.content, "label");
        }
        other => panic!("expected an inline text draft, got {other:?}"),
    }
    assert!(
        state.displayed_annotation(0).is_none(),
        "the committed label is hidden while its draft is edited"
    );
}

#[test]
fn test_inline_field_paints_transparent_glyphs_over_the_label() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    let annotation = test_text([40.0, 50.0], "label", 0.2);
    let ink = match &annotation {
        Annotation::Text { color, .. } => *color,
        _ => panic!("expected text"),
    };
    add_test_text(&mut state, annotation);
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let texts = text_shapes(shapes);
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let painted: String = texts
        .iter()
        .filter(|text| text.override_text_color == Some(ink_color))
        .map(|text| text.galley.text().to_owned())
        .collect();
    assert_eq!(
        painted, "label",
        "the painted label stays visible as one shape per glyph"
    );
    assert!(
        texts
            .iter()
            .filter(|text| text.galley.text() == "label")
            .all(|text| text
                .galley
                .job
                .sections
                .iter()
                .all(|section| section.format.color == Color32::TRANSPARENT)),
        "the hidden inline field must add no visible glyphs over the label"
    );
    let selection_fill = crate::theme::inline_selection_fill(crate::theme::tokens(&ctx));
    assert!(
        !texts
            .iter()
            .any(|text| crate::test_support::text_vertex_colors(text).contains(&selection_fill)),
        "the hidden field must not paint its own selection"
    );
}

#[test]
fn test_open_text_draft_paints_no_opaque_frame_over_the_label() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    let annotation = test_text([40.0, 50.0], "label", 0.0);
    let ink = match &annotation {
        Annotation::Text { color, .. } => *color,
        _ => panic!("expected text"),
    };
    add_test_text(&mut state, annotation);
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let mut flattened = Vec::new();
    flatten_shapes(&shapes, &mut flattened);
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let label_rects: Vec<(usize, Rect)> = flattened
        .iter()
        .enumerate()
        .filter_map(|(index, shape)| match shape {
            Shape::Text(text) if text.override_text_color == Some(ink_color) => {
                Some((index, text.visual_bounding_rect()))
            }
            _ => None,
        })
        .collect();
    assert!(!label_rects.is_empty(), "the painted label is present");

    for (index, label_rect) in label_rects {
        assert!(
            !flattened[index + 1..].iter().any(|shape| match shape {
                Shape::Rect(rect) => rect.fill.a() > 0 && rect.rect.intersects(label_rect),
                _ => false,
            }),
            "the inline field must not paint an opaque background over a label glyph"
        );
    }
}

/// Store a character selection in the inline label field.
fn select_inline_chars(ctx: &egui::Context, range: egui::text::CCursorRange) {
    let id = inline_text_id();
    let mut edit = egui::TextEdit::load_state(ctx, id).expect("the inline field keeps its state");
    edit.cursor.set_char_range(Some(range));
    egui::TextEdit::store_state(ctx, id, edit);
}

/// The stored character selection of the inline label field.
fn inline_selection(ctx: &egui::Context) -> Option<egui::text::CCursorRange> {
    egui::TextEdit::load_state(ctx, inline_text_id())
        .expect("the inline field keeps its state")
        .cursor
        .char_range()
}

#[test]
fn test_inline_selection_stays_translucent_over_the_label() {
    for (setting, ink) in [
        (ThemeSetting::Light, [33, 33, 33, 255]),
        (ThemeSetting::Dark, [255, 255, 255, 255]),
    ] {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        crate::theme::apply(&ctx, setting);

        let mut state = test_state(200, 150);
        add_test_text(
            &mut state,
            Annotation::Text {
                position: [40.0, 50.0],
                content: "label".to_string(),
                color: ink,
                font_size: 24.0,
                rotation_radians: 0.0,
            },
        );
        assert!(state.begin_text_edit(0));
        ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
        run_frame(&ctx, &mut state, Vec::new());
        select_inline_chars(
            &ctx,
            egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(5)),
        );
        run_frame(&ctx, &mut state, Vec::new());
        let selection = inline_selection(&ctx).expect("the inline field keeps a selection");
        let [selection_start, selection_end] = selection.sorted();
        assert_ne!(
            selection_start.index, selection_end.index,
            "the test must select characters in the label"
        );

        let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
        let mut flattened = Vec::new();
        flatten_shapes(&shapes, &mut flattened);
        let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
        let label_index = flattened
            .iter()
            .rposition(|shape| match shape {
                Shape::Text(text) => text.override_text_color == Some(ink_color),
                _ => false,
            })
            .expect("the canvas paints the label in its ink");
        let fill = crate::theme::inline_selection_fill(crate::theme::tokens(&ctx));
        let selection_quads: Vec<usize> = flattened
            .iter()
            .enumerate()
            .filter_map(|(index, shape)| match shape {
                Shape::Path(path) if path.fill == fill && path.closed => Some(index),
                _ => None,
            })
            .collect();
        assert!(
            !selection_quads.is_empty(),
            "the canvas must paint the translucent selection fill"
        );
        assert!(
            selection_quads.iter().all(|index| *index > label_index),
            "the selection fill must be painted above the label glyphs"
        );
        assert!(
            fill.a() == crate::theme::INLINE_SELECTION_ALPHA,
            "the canvas selection keeps the translucent accent alpha"
        );
        let field_visible = flattened.iter().any(|shape| match shape {
            Shape::Text(text) => {
                text.galley.text() == "label"
                    && crate::test_support::text_vertex_colors(text).contains(&fill)
            }
            _ => false,
        });
        assert!(
            !field_visible,
            "the hidden field must not paint a visible selection"
        );
    }
}

/// Closed selection quads painted with `fill`.
fn selection_polygons(shapes: &[Shape], fill: Color32) -> Vec<Vec<Pos2>> {
    let mut flattened = Vec::new();
    flatten_shapes(shapes, &mut flattened);
    flattened
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Path(path) if path.closed && path.fill == fill => Some(path.points),
            _ => None,
        })
        .collect()
}

/// Line segments painted with the inline caret stroke.
fn caret_lines(shapes: &[Shape], color: Color32) -> Vec<[Pos2; 2]> {
    let mut flattened = Vec::new();
    flatten_shapes(shapes, &mut flattened);
    flattened
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::LineSegment { points, stroke } if stroke.color == color => Some(points),
            _ => None,
        })
        .collect()
}

#[test]
fn test_rotated_inline_selection_and_click_follow_glyphs() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let annotation = test_text([30.0, 40.0], "abcd", std::f32::consts::FRAC_PI_2);
    let ink = match &annotation {
        Annotation::Text { color, .. } => *color,
        _ => panic!("expected text"),
    };
    add_test_text(&mut state, annotation.clone());
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(1), egui::text::CCursor::new(3)),
    );
    run_frame(&ctx, &mut state, Vec::new());

    let transform = settled_canvas_transform(&ctx, &mut state);
    let layout = layout_text("abcd", 24.0).expect("the bundled font loads");
    let position = annotation_position(&annotation);
    let rotation = std::f32::consts::FRAC_PI_2;
    let pivot = layout.bounds.pivot_at(position);
    let expected = |local: [f32; 2]| {
        Pos2::from(transform.image_to_screen(rotate_about(
            [position[0] + local[0], position[1] + local[1]],
            pivot,
            rotation,
        )))
    };
    let x0 = layout.caret_at(1)[0];
    let x1 = layout.caret_at(3)[0];
    let quad = [
        expected([x0, 0.0]),
        expected([x1, 0.0]),
        expected([x1, layout.font_size]),
        expected([x0, layout.font_size]),
    ];

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let fill = crate::theme::inline_selection_fill(crate::theme::tokens(&ctx));
    let polygons = selection_polygons(&shapes, fill);
    assert_eq!(polygons.len(), 1, "one rotated line segment is selected");
    for expected in quad {
        assert!(
            polygons[0]
                .iter()
                .any(|point| (*point - expected).length() < 1e-3),
            "the rotated selection keeps a corner at {expected:?}: {:?}",
            polygons[0]
        );
    }

    let caret = crate::theme::inline_caret_stroke(crate::theme::tokens(&ctx));
    let carets = caret_lines(&shapes, caret.color);
    assert_eq!(carets.len(), 1, "one caret is painted at the primary end");
    let primary_top = expected([layout.caret_at(3)[0], 0.0]);
    let primary_bottom = expected([layout.caret_at(3)[0], layout.font_size]);
    for expected in [primary_top, primary_bottom] {
        assert!(
            carets[0]
                .iter()
                .any(|point| (*point - expected).length() < 1e-3),
            "the caret keeps its rotated endpoint at {expected:?}"
        );
    }

    let click = expected([layout.caret_at(2)[0], layout.font_size / 2.0]);
    click_canvas_at(&ctx, &mut state, click);
    let typed =
        crate::test_support::frame_shapes(&ctx, vec![egui::Event::Text("X".to_string())], |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => assert_eq!(
            draft.content, "abXcd",
            "the click must place the caret between the rotated glyphs"
        ),
        other => panic!("expected a text draft, got {other:?}"),
    }
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let painted: String = text_shapes(typed)
        .into_iter()
        .filter(|text| text.override_text_color == Some(ink_color))
        .map(|text| text.galley.text().to_owned())
        .collect();
    assert_eq!(painted, "abXcd", "the canvas paints the edited text");
}

#[test]
fn test_long_inline_selection_stays_at_canvas_glyphs() {
    let ctx = editor_context();
    let mut state = test_state(2000, 150);
    let content = "A".repeat(40);
    add_test_text(
        &mut state,
        Annotation::Text {
            position: [10.0, 20.0],
            content: content.clone(),
            color: [33, 33, 33, 255],
            font_size: 32.0,
            rotation_radians: 0.0,
        },
    );
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    // The wide capture opens fitted; at 100% the selected tail lies past the
    // old field width on screen.
    state.reset_zoom();
    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(34), egui::text::CCursor::new(40)),
    );
    run_frame(&ctx, &mut state, Vec::new());
    let transform = settled_canvas_transform(&ctx, &mut state);
    let layout = layout_text(&content, 32.0).expect("the bundled font loads");
    let position = [10.0, 20.0];

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let fill = crate::theme::inline_selection_fill(crate::theme::tokens(&ctx));
    let polygons = selection_polygons(&shapes, fill);
    assert_eq!(polygons.len(), 1, "the tail selection paints one quad");
    let x0 = layout.caret_at(34)[0];
    let x1 = layout.caret_at(40)[0];
    let expected_left = Pos2::from(transform.image_to_screen([position[0] + x0, position[1]]));
    let expected_right = Pos2::from(transform.image_to_screen([position[0] + x1, position[1]]));
    let origin = Pos2::from(transform.image_to_screen(position));
    assert!(
        expected_left.x - origin.x > 240.0,
        "the selection must start beyond the old 240 pt field width"
    );
    assert!(
        polygons[0]
            .iter()
            .any(|point| (*point - expected_left).length() < 1e-3)
            && polygons[0]
                .iter()
                .any(|point| (*point - expected_right).length() < 1e-3),
        "both selection ends must sit on the visible glyphs"
    );

    let pan = state.pan;
    let zoom = state.zoom;
    click_canvas_at(&ctx, &mut state, expected_right);
    run_frame(&ctx, &mut state, vec![egui::Event::Text("B".to_string())]);
    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => {
            assert_eq!(draft.content.chars().count(), 41);
            assert!(draft.content.ends_with('B'));
        }
        other => panic!("expected a text draft, got {other:?}"),
    }
    assert_eq!(state.pan, pan, "typing must not move the canvas origin");
    assert_eq!(state.zoom, zoom, "typing must not change the canvas scale");
}

#[test]
fn test_pasted_lines_show_selection_on_both_rows() {
    let ctx = editor_context();
    let mut state = test_state(300, 150);
    let original = test_text([20.0, 20.0], "old", 0.0);
    add_test_text(&mut state, original.clone());
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(3)),
    );
    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::Paste("two\nlines".to_string())],
    );
    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => assert_eq!(
            draft.content, "two\nlines",
            "pasting replaces the selection and keeps both lines"
        ),
        other => panic!("expected a text draft, got {other:?}"),
    }
    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(1), egui::text::CCursor::new(5)),
    );
    run_frame(&ctx, &mut state, Vec::new());

    let transform = settled_canvas_transform(&ctx, &mut state);
    let layout = layout_text("two\nlines", 24.0).expect("the bundled font loads");
    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let fill = crate::theme::inline_selection_fill(crate::theme::tokens(&ctx));
    let polygons = selection_polygons(&shapes, fill);
    assert_eq!(
        polygons.len(),
        2,
        "a selection across a newline paints one quad per row"
    );
    let step = layout.line_height * transform.points_per_pixel();
    let rows: Vec<f32> = polygons.iter().map(|polygon| polygon[0].y).collect();
    assert!(
        ((rows[0] - rows[1]).abs() - step).abs() < 1e-3,
        "the two selection rows sit one line height apart: {rows:?}"
    );
    let caret = crate::theme::inline_caret_stroke(crate::theme::tokens(&ctx));
    let carets = caret_lines(&shapes, caret.color);
    assert_eq!(carets.len(), 1);
    let second_row = Pos2::from(
        transform.image_to_screen([20.0 + layout.caret_at(5)[0], 20.0 + layout.line_top(1)]),
    );
    assert!(
        carets[0]
            .iter()
            .any(|point| (point.y - second_row.y).abs() < 1e-3),
        "the caret sits on the second row"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Enter, egui::Modifiers::default())],
    );
    assert!(state.active_draft.is_none(), "Enter commits the draft");
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(
            content, "two lines",
            "the committed label joins the pasted lines with spaces"
        ),
        other => panic!("expected text, got {other:?}"),
    }
    assert!(state.document.can_undo());
    assert!(state.undo());
    assert_eq!(
        state.document.annotations,
        vec![original],
        "the pasted edit is one undo step"
    );
}

#[test]
fn test_edit_frame_paints_only_current_text_or_hint() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let ink = [33, 33, 33, 255];
    let annotation = Annotation::Text {
        position: [40.0, 50.0],
        content: "before".to_string(),
        color: ink,
        font_size: 24.0,
        rotation_radians: 0.0,
    };
    add_test_text(&mut state, annotation);
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(6)),
    );
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let fill = crate::theme::inline_selection_fill(crate::theme::tokens(&ctx));
    let caret = crate::theme::inline_caret_stroke(crate::theme::tokens(&ctx));

    let typed = crate::test_support::frame_shapes(
        &ctx,
        vec![egui::Event::Text("after".to_string())],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );
    let painted: String = text_shapes(typed.clone())
        .into_iter()
        .filter(|text| text.override_text_color == Some(ink_color))
        .map(|text| text.galley.text().to_owned())
        .collect();
    assert_eq!(
        painted, "after",
        "the replacement frame paints only new ink"
    );
    assert!(
        selection_polygons(&typed, fill).is_empty(),
        "the replacement frame paints no stale selection"
    );
    assert_eq!(
        caret_lines(&typed, caret.color).len(),
        1,
        "the replacement frame paints its own caret"
    );

    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(5)),
    );
    let deleted = crate::test_support::frame_shapes(
        &ctx,
        vec![key_event(egui::Key::Backspace, egui::Modifiers::default())],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );
    let deleted_texts = text_shapes(deleted.clone());
    let hints: Vec<_> = deleted_texts
        .iter()
        .filter(|text| {
            text.galley.text() == INLINE_HINT_TEXT
                && text.galley.job.sections[0].format.color == crate::theme::tokens(&ctx).muted
        })
        .collect();
    assert_eq!(hints.len(), 1, "the empty draft paints one hint");
    assert!(
        !deleted_texts
            .iter()
            .any(|text| text.override_text_color == Some(ink_color)),
        "the empty draft paints no old glyphs"
    );
    assert!(
        selection_polygons(&deleted, fill).is_empty(),
        "the empty draft paints no selection"
    );

    let escaped = crate::test_support::frame_shapes(
        &ctx,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );
    let restored: String = text_shapes(escaped)
        .into_iter()
        .filter(|text| text.override_text_color == Some(ink_color))
        .map(|text| text.galley.text().to_owned())
        .collect();
    assert_eq!(
        restored, "before",
        "Escape paints the committed ink on its own frame"
    );
}

#[test]
fn test_inline_press_and_release_in_one_frame_leaves_no_drag() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_text(&mut state, test_text([40.0, 50.0], "label", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    let transform = settled_canvas_transform(&ctx, &mut state);
    let layout = layout_text("label", 24.0).expect("the bundled font loads");
    let point = Pos2::from(
        transform.image_to_screen([40.0 + layout.caret_at(3)[0], 50.0 + layout.font_size / 2.0]),
    );

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(point),
            pointer_button(point, true),
            pointer_button(point, false),
        ],
    );
    assert!(
        state.gestures.inline_drag().is_none(),
        "a press and release in one frame must not leave a drag anchor"
    );

    let hover = Pos2::from(
        transform.image_to_screen([40.0 + layout.caret_at(5)[0], 50.0 + layout.font_size / 2.0]),
    );
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(hover)]);
    let selection = inline_selection(&ctx).expect("the field keeps its range");
    assert_eq!(
        selection.primary.index, selection.secondary.index,
        "hovering with the button up must not extend a selection"
    );
    assert_eq!(
        selection.primary.index, 3,
        "the click places one collapsed caret"
    );
}

#[test]
fn test_interrupt_canvas_gesture_clears_inline_drag_and_outside_press_commits() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_text(&mut state, test_text([40.0, 50.0], "before", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    let transform = settled_canvas_transform(&ctx, &mut state);
    let layout = layout_text("before", 24.0).expect("the bundled font loads");
    let point = Pos2::from(
        transform.image_to_screen([40.0 + layout.caret_at(2)[0], 50.0 + layout.font_size / 2.0]),
    );
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(point),
            pointer_button(point, true),
        ],
    );
    assert!(
        state.gestures.inline_drag().is_some(),
        "the press arms a drag"
    );

    state.interrupt_window_canvas_gesture();
    assert!(
        state.gestures.inline_drag().is_none(),
        "interrupting the canvas gesture must drop the inline drag"
    );

    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "after".to_string();
    }
    click_canvas_at(&ctx, &mut state, egui::pos2(700.0, 500.0));

    assert!(state.active_draft.is_none(), "the outside press commits");
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(content, "after"),
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_enter_and_tool_letter_in_one_frame_commits_without_typing() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_text(&mut state, test_text([40.0, 50.0], "label", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());

    run_frame(
        &ctx,
        &mut state,
        vec![
            key_event(egui::Key::Enter, egui::Modifiers::default()),
            key_event(egui::Key::H, egui::Modifiers::default()),
            egui::Event::Text("h".to_string()),
        ],
    );

    assert!(state.active_draft.is_none(), "Enter commits the draft");
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(
            content, "label",
            "the letter after Enter must not be typed into the label"
        ),
        other => panic!("expected text, got {other:?}"),
    }
    assert_eq!(
        state.active_tool,
        ToolKind::Highlight,
        "the letter after Enter still selects its tool"
    );
}

#[test]
fn test_enter_after_ime_commit_in_one_frame_commits() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_text(&mut state, test_text([40.0, 50.0], "a", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("x".to_string())),
            egui::Event::Ime(egui::ImeEvent::Commit("x".to_string())),
            egui::Event::Ime(egui::ImeEvent::Disabled),
            key_event(egui::Key::Enter, egui::Modifiers::default()),
        ],
    );

    assert!(
        state.active_draft.is_none(),
        "an Enter after the IME commit commits the label"
    );
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(content, "ax"),
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_long_inline_field_end_and_command_right_reach_the_end() {
    let ctx = editor_context();
    let mut state = test_state(2000, 150);
    let content = "A".repeat(2000);
    add_test_text(
        &mut state,
        Annotation::Text {
            position: [20.0, 20.0],
            content: content.clone(),
            color: [33, 33, 33, 255],
            font_size: 8.0,
            rotation_radians: 0.0,
        },
    );
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());

    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(0)),
    );
    run_frame(&ctx, &mut state, Vec::new());
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::End, egui::Modifiers::default())],
    );
    assert_eq!(
        inline_selection(&ctx)
            .expect("the field keeps a range")
            .primary
            .index,
        content.chars().count(),
        "End reaches the end of a 2000-character label at 2x"
    );

    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(0)),
    );
    run_frame(&ctx, &mut state, Vec::new());
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::ArrowRight, command_modifiers())],
    );
    assert_eq!(
        inline_selection(&ctx)
            .expect("the field keeps a range")
            .primary
            .index,
        content.chars().count(),
        "Command-Right reaches the end of a 2000-character label at 2x"
    );
}

#[test]
fn test_double_click_open_label_selects_the_word_and_shows_text_cursor() {
    let ctx = editor_context();
    let mut state = test_state(400, 150);
    add_test_text(&mut state, test_text([20.0, 20.0], "hello world", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    let transform = settled_canvas_transform(&ctx, &mut state);
    let layout = layout_text("hello world", 24.0).expect("the bundled font loads");
    let point = Pos2::from(
        transform.image_to_screen([20.0 + layout.caret_at(2)[0], 20.0 + layout.font_size / 2.0]),
    );

    let mut cursor = egui::CursorIcon::Default;
    crate::test_support::run_frame(&ctx, vec![egui::Event::PointerMoved(point)], |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
        ctx.output(|output| cursor = output.cursor_icon);
    });
    assert_eq!(
        cursor,
        egui::CursorIcon::Text,
        "hovering an open label shows the text cursor"
    );

    click_canvas_at(&ctx, &mut state, point);
    click_canvas_at(&ctx, &mut state, point);
    let selection = inline_selection(&ctx).expect("the field keeps a range");
    assert_eq!(
        selection.sorted().map(|cursor| cursor.index),
        [0, 5],
        "a double click selects the word under the pointer"
    );
}

#[test]
fn test_double_click_word_uses_the_click_position_not_a_later_move() {
    let ctx = editor_context();
    let mut state = test_state(400, 150);
    add_test_text(&mut state, test_text([20.0, 20.0], "hello world", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    let transform = settled_canvas_transform(&ctx, &mut state);
    let layout = layout_text("hello world", 24.0).expect("the bundled font loads");
    let point = |index: usize| {
        Pos2::from(transform.image_to_screen([
            20.0 + layout.caret_at(index)[0],
            20.0 + layout.font_size / 2.0,
        ]))
    };
    let first_word = point(2);
    let later_move = point(8);

    click_canvas_at(&ctx, &mut state, first_word);
    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(first_word),
            pointer_button(first_word, true),
        ],
    );
    run_frame(
        &ctx,
        &mut state,
        vec![
            pointer_button(first_word, false),
            egui::Event::PointerMoved(later_move),
        ],
    );

    let selection = inline_selection(&ctx).expect("the field keeps a range");
    assert_eq!(
        selection.sorted().map(|cursor| cursor.index),
        [0, 5],
        "a move after the double click must not change the selected word"
    );
}

#[test]
fn test_inline_caret_repaints_at_the_next_blink_change() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_text(&mut state, test_text([40.0, 50.0], "label", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    // The first frame picks the open zoom and asks for a repaint, which egui
    // also carries into the frame after it.
    let _ = run_editor_output(&ctx, &mut state, 0.0, true, Vec::new());
    let _ = run_editor_output(&ctx, &mut state, 0.0, true, Vec::new());
    let output = run_editor_output(&ctx, &mut state, 0.1, true, Vec::new());
    let delay = output
        .viewport_output
        .get(&egui::ViewportId::ROOT)
        .expect("the root viewport reports a repaint delay")
        .repaint_delay;
    assert!(
        (delay.as_secs_f32() - 0.4).abs() < 0.05,
        "the visible caret must wake at the next visibility change, got {delay:?}"
    );
}

#[test]
fn test_inline_caret_blink_changes_at_the_next_visibility_toggle() {
    let mut style = egui::style::TextCursorStyle {
        on_duration: 0.5,
        off_duration: 0.5,
        blink: true,
        ..Default::default()
    };

    let (visible, next) = inline_caret_blink(0.1, &style);
    assert!(visible, "the caret is visible in the on half");
    assert!(
        (next - 0.4).abs() < 1e-6,
        "a visible caret wakes when it turns off, got {next}"
    );

    let (visible, next) = inline_caret_blink(0.6, &style);
    assert!(!visible, "the caret is hidden in the off half");
    assert!(
        (next - 0.4).abs() < 1e-6,
        "a hidden caret wakes when it turns on, got {next}"
    );

    style.blink = false;
    let (visible, _) = inline_caret_blink(0.6, &style);
    assert!(visible, "a still caret stays visible");
}

#[test]
fn test_inline_caret_hides_when_window_is_inactive() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_text(&mut state, test_text([40.0, 50.0], "label", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    let _ = run_editor_output(&ctx, &mut state, 0.1, true, Vec::new());
    let output = run_editor_output(&ctx, &mut state, 0.2, false, Vec::new());

    let caret = crate::theme::inline_caret_stroke(crate::theme::tokens(&ctx));
    let mut flattened = Vec::new();
    let shapes: Vec<Shape> = output
        .shapes
        .into_iter()
        .map(|clipped| clipped.shape)
        .collect();
    flatten_shapes(&shapes, &mut flattened);
    assert!(
        !flattened.iter().any(|shape| matches!(
            shape,
            Shape::LineSegment { stroke, .. } if stroke.color == caret.color
        )),
        "an inactive editor must not paint the caret"
    );
}

/// Ink text shapes and their clip rectangles from one frame.
fn ink_shapes_with_clips(
    output: &egui::FullOutput,
    ink: Color32,
) -> Vec<(Rect, egui::epaint::TextShape)> {
    output
        .shapes
        .iter()
        .filter_map(|clipped| match &clipped.shape {
            Shape::Text(text) if text.override_text_color == Some(ink) => {
                Some((clipped.clip_rect, text.clone()))
            }
            _ => None,
        })
        .collect()
}

fn growing_commit_transforms(state: &mut EditorState) -> (ViewportTransform, f32) {
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let transform = ViewportTransform::new(
        [canvas.min.x, canvas.min.y],
        [canvas.width(), canvas.height()],
        [state.document.width(), state.document.height()],
        state.zoom,
        state.pan,
        2.0,
    );
    (
        transform,
        transform.image_to_screen([state.document.width() as f32, 0.0])[0],
    )
}

#[test]
fn test_growing_text_commit_paints_unclipped_for_enter_and_click_away() {
    let ink = Color32::from_rgba_unmultiplied(0, 0, 0, 255);

    for click_away in [false, true] {
        let ctx = editor_context();
        let mut state = test_state(200, 150);
        state.active_color = [0, 0, 0, 255];
        state.active_draft = Some(ActiveDraft::Text(TextDraft {
            placement: TextPlacement::Label {
                position: [190.0, 20.0],
                rotation_radians: 0.0,
            },
            content: "HHHHHHHH".to_string(),
            editing: None,
            field_needs_reset: true,
        }));
        ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
        run_frame(&ctx, &mut state, Vec::new());
        let width = state.document.width();

        let events = if click_away {
            let outside = egui::pos2(700.0, 500.0);
            vec![
                egui::Event::PointerMoved(outside),
                pointer_button(outside, true),
            ]
        } else {
            vec![key_event(egui::Key::Enter, egui::Modifiers::default())]
        };
        let output = run_editor_output(&ctx, &mut state, 0.1, true, events);
        assert!(
            state.document.width() > width,
            "the {} commit grows the image",
            if click_away { "click-away" } else { "Enter" }
        );
        let (_, right) = growing_commit_transforms(&mut state);
        let shapes = ink_shapes_with_clips(&output, ink);
        assert!(!shapes.is_empty(), "the committed label is painted");
        for (clip, _) in shapes {
            assert!(
                clip.right() >= right - 1.0,
                "the {} commit must paint with the grown image clip: {} vs {right}",
                if click_away { "click-away" } else { "Enter" },
                clip.right()
            );
        }
    }
}

#[test]
fn test_inline_press_move_release_in_one_frame_selects_the_moved_range() {
    let ctx = editor_context();
    let mut state = test_state(300, 150);
    add_test_text(&mut state, test_text([20.0, 20.0], "abcdef", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    let transform = settled_canvas_transform(&ctx, &mut state);
    let layout = layout_text("abcdef", 24.0).expect("the bundled font loads");
    let point = |index: usize| {
        Pos2::from(transform.image_to_screen([
            20.0 + layout.caret_at(index)[0],
            20.0 + layout.font_size / 2.0,
        ]))
    };
    let press = point(1);
    let release = point(4);

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
            egui::Event::PointerMoved(release),
            pointer_button(release, false),
        ],
    );

    let selection = inline_selection(&ctx).expect("the field keeps a range");
    assert_eq!(
        selection.sorted().map(|cursor| cursor.index),
        [1, 4],
        "the release position is the primary end of the one-frame drag"
    );
}

#[test]
fn test_enter_then_preedit_in_one_frame_commits_before_the_preedit() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    add_test_text(&mut state, test_text([40.0, 50.0], "a", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());

    run_frame(
        &ctx,
        &mut state,
        vec![
            key_event(egui::Key::Enter, egui::Modifiers::default()),
            egui::Event::Ime(egui::ImeEvent::Enabled),
            egui::Event::Ime(egui::ImeEvent::Preedit("x".to_string())),
        ],
    );

    assert!(
        state.active_draft.is_none(),
        "an Enter before a new composition commits the label"
    );
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(content, "a"),
        other => panic!("expected text, got {other:?}"),
    }
}

#[test]
fn test_pasted_crlf_keeps_caret_and_canvas_on_the_same_break() {
    let ctx = editor_context();
    let mut state = test_state(300, 150);
    add_test_text(&mut state, test_text([20.0, 20.0], "ab", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(2)),
    );
    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::Paste("ab\r\ncd".to_string())],
    );
    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => assert_eq!(
            draft.content, "ab\ncd",
            "pasting keeps one line break and no carriage return"
        ),
        other => panic!("expected a text draft, got {other:?}"),
    }

    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(0)),
    );
    run_frame(&ctx, &mut state, Vec::new());
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::End, egui::Modifiers::default())],
    );
    run_frame(&ctx, &mut state, vec![egui::Event::Text("X".to_string())]);
    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => assert_eq!(
            draft.content, "abX\ncd",
            "typing at End inserts at the painted line end"
        ),
        other => panic!("expected a text draft, got {other:?}"),
    }
}

#[test]
fn test_inline_enter_commits_one_undo_step() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    let original = test_text([40.0, 50.0], "before", 0.0);
    add_test_text(&mut state, original.clone());
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "after".to_string();
    }

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Enter, egui::Modifiers::default())],
    );

    assert!(state.active_draft.is_none(), "Enter ends the inline edit");
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(content, "after"),
        other => panic!("expected text, got {other:?}"),
    }
    assert!(state.document.can_undo());
    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![original]);
    assert!(
        !state.document.can_undo(),
        "one inline commit is one undo step"
    );
}

#[test]
fn test_inline_escape_restores_original_text() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    let original = test_text([40.0, 50.0], "before", 0.4);
    add_test_text(&mut state, original.clone());
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "changed".to_string();
    }

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );

    assert!(state.active_draft.is_none());
    assert_eq!(state.document.annotations, vec![original.clone()]);
    assert!(!state.document.can_undo(), "Escape adds no history");
    assert_eq!(
        state.displayed_annotation(0),
        Some(&original),
        "the unchanged original is revealed"
    );
}

#[test]
fn test_escape_then_edit_second_label_types_without_replacing_selection() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(300, 150);
    let first = test_text([20.0, 20.0], "first", 0.0);
    let second = test_text([20.0, 90.0], "second", 0.0);
    add_test_text(&mut state, first.clone());
    add_test_text(&mut state, second.clone());
    let transform = settled_canvas_transform(&ctx, &mut state);

    let first_target = Pos2::from(transform.image_to_screen(text_centre(&first)));
    click_canvas_at(&ctx, &mut state, first_target);
    click_canvas_at(&ctx, &mut state, first_target);
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::A, command_modifiers())],
    );
    let selected = inline_selection(&ctx).expect("the first label holds a selection");
    assert_eq!(
        selected.sorted().map(|cursor| cursor.index),
        [0, "first".chars().count()],
        "the command shortcut selects the whole first label"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
    );
    assert!(
        state.active_draft.is_none(),
        "Escape discards the first edit"
    );

    // Let egui's double-click window from the first label expire.
    for _ in 0..60 {
        run_frame(&ctx, &mut state, Vec::new());
    }
    let second_target = Pos2::from(transform.image_to_screen(text_centre(&second)));
    click_canvas_at(&ctx, &mut state, second_target);
    click_canvas_at(&ctx, &mut state, second_target);
    let reopened = inline_selection(&ctx).expect("the second label holds a cursor");
    assert_eq!(
        reopened.primary.index, reopened.secondary.index,
        "reopening another label starts with a collapsed cursor"
    );
    assert_eq!(
        reopened.primary.index,
        "second".chars().count(),
        "the reopened cursor sits at the end of the new label"
    );

    run_frame(
        &ctx,
        &mut state,
        vec![
            key_event(egui::Key::T, egui::Modifiers::default()),
            egui::Event::Text("t".to_string()),
        ],
    );

    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => assert_eq!(
            draft.content, "secondt",
            "typing must keep every original character of the second label"
        ),
        other => panic!("expected an inline text draft, got {other:?}"),
    }
    assert_eq!(
        state.active_tool,
        ToolKind::Arrow,
        "a tool letter typed into the field must not switch tools"
    );
    assert_eq!(
        state.document.annotations[0], first,
        "the first label keeps its committed text"
    );
}

#[test]
fn test_inline_selection_survives_redraw_within_draft() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    add_test_text(&mut state, test_text([40.0, 50.0], "label", 0.0));
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());

    select_inline_chars(
        &ctx,
        egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(3)),
    );
    run_frame(&ctx, &mut state, Vec::new());
    run_frame(&ctx, &mut state, Vec::new());

    let selection = inline_selection(&ctx).expect("the inline field keeps a selection");
    assert_eq!(
        selection.sorted().map(|cursor| cursor.index),
        [0, 3],
        "a redraw inside one draft must not reset its selection"
    );
}

#[test]
fn test_click_outside_commits_existing_text_once() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    let original = test_text([40.0, 50.0], "before", 0.0);
    add_test_text(&mut state, original.clone());
    assert!(state.begin_text_edit(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    run_frame(&ctx, &mut state, Vec::new());
    if let Some(ActiveDraft::Text(draft)) = state.active_draft.as_mut() {
        draft.content = "after".to_string();
    }

    click_canvas_at(&ctx, &mut state, egui::pos2(700.0, 500.0));

    assert!(state.active_draft.is_none(), "the outside press commits");
    match &state.document.annotations[0] {
        Annotation::Text { content, .. } => assert_eq!(content, "after"),
        other => panic!("expected text, got {other:?}"),
    }
    assert_eq!(state.document.annotations.len(), 1);
    assert!(state.document.can_undo());
    assert!(state.undo());
    assert_eq!(state.document.annotations, vec![original]);
    assert!(
        !state.document.can_undo(),
        "the outside click commits exactly once"
    );
}

#[test]
fn test_inline_backspace_and_delete_edit_characters_only() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Text);
    add_test_arrow(
        &mut state,
        test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
    );
    let transform = settled_canvas_transform(&ctx, &mut state);
    let empty = Pos2::from(transform.image_to_screen([160.0, 120.0]));
    click_canvas_at(&ctx, &mut state, empty);
    assert!(matches!(state.active_draft, Some(ActiveDraft::Text(_))));
    state.selection = Some(SelectedItem::Annotation(0));
    ctx.memory_mut(|memory| memory.request_focus(inline_text_id()));
    crate::test_support::run_frame(&ctx, vec![egui::Event::Text("ab".to_string())], |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    crate::test_support::run_frame(
        &ctx,
        vec![key_event(egui::Key::Backspace, egui::Modifiers::default())],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );
    crate::test_support::run_frame(
        &ctx,
        vec![key_event(egui::Key::Home, egui::Modifiers::default())],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );
    crate::test_support::run_frame(
        &ctx,
        vec![key_event(egui::Key::Delete, egui::Modifiers::default())],
        |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        },
    );

    match &state.active_draft {
        Some(ActiveDraft::Text(draft)) => assert_eq!(
            draft.content, "",
            "Backspace and Delete edit the focused field instead of the selection"
        ),
        other => panic!("expected a text draft, got {other:?}"),
    }
    assert_eq!(state.document.annotations.len(), 1, "the arrow survives");
}

#[test]
fn test_callout_pasted_line_break_commits_as_a_space() {
    let ctx = editor_context();
    let mut state = test_state(300, 200);
    state.select_tool(ToolKind::Callout);

    let end = start_canvas_drag(&ctx, &mut state, egui::vec2(60.0, -40.0));
    run_frame(&ctx, &mut state, vec![egui::Event::PointerMoved(end)]);
    run_frame(&ctx, &mut state, vec![pointer_button(end, false)]);
    run_frame(
        &ctx,
        &mut state,
        vec![egui::Event::Paste("first\nsecond".to_string())],
    );
    run_frame(
        &ctx,
        &mut state,
        vec![key_event(egui::Key::Enter, egui::Modifiers::default())],
    );

    let (content, font_size) = match &state.document.annotations[0] {
        Annotation::Callout {
            content, font_size, ..
        } => (content.clone(), *font_size),
        other => panic!("expected a callout, got {other:?}"),
    };
    assert_eq!(
        content, "first second",
        "a callout commits one line, like the Text tool"
    );
    let layout = layout_text(&content, font_size).expect("the callout lays out");
    assert_eq!(
        layout.lines.len(),
        1,
        "the committed callout is laid out as one line"
    );
}

fn empty_callout_draft(anchor: [f32; 2], head: [f32; 2]) -> TextDraft {
    TextDraft {
        placement: TextPlacement::Callout { anchor, head },
        content: String::new(),
        editing: None,
        field_needs_reset: false,
    }
}

#[test]
fn test_empty_callout_draft_centres_its_hint_box_on_the_anchor() {
    let anchor = [100.0, 100.0];
    let head = [260.0, 20.0];
    let font_size = 24.0;
    let draft = empty_callout_draft(anchor, head);

    let layout = inline_placement_layout(&draft, font_size).expect("the hint lays out");
    let position = draft.top_left(&layout);
    let centre = [
        position[0] + layout.bounds.centre[0],
        position[1] + layout.bounds.centre[1],
    ];
    assert!(
        (centre[0] - anchor[0]).abs() < 1e-4 && (centre[1] - anchor[1]).abs() < 1e-4,
        "the hint box centre must sit on the anchor: {centre:?} vs {anchor:?}"
    );
    assert_eq!(
        layout.caret_at(0)[0],
        0.0,
        "the hint layout puts its only caret at the left edge of the box"
    );
}

#[test]
fn test_empty_callout_draft_tail_leaves_the_hint_edge_and_the_arrow_clears_it() {
    let anchor = [100.0, 100.0];
    let head = [300.0, 100.0];
    let font_size = 24.0;
    let draft = empty_callout_draft(anchor, head);

    let layout = inline_placement_layout(&draft, font_size).expect("the hint lays out");
    let position = draft.top_left(&layout);
    let right = position[0] + layout.bounds.size[0];
    let top = position[1];
    let bottom = top + layout.bounds.size[1];
    let geometry = callout_geometry_with_layout(anchor, head, &layout, font_size);

    assert!(
        (geometry.tail[0] - right).abs() < 1e-4
            && geometry.tail[1] >= top
            && geometry.tail[1] <= bottom,
        "the tail must leave the right hint edge, got {:?} for {:?}",
        geometry.tail,
        (position, layout.bounds.size)
    );

    let arrow = geometry
        .arrow
        .expect("an outside head keeps the arrow drawable");
    let interior = |point: [f32; 2]| {
        point[0] > position[0] + 1e-3
            && point[0] < right - 1e-3
            && point[1] > top + 1e-3
            && point[1] < bottom - 1e-3
    };
    assert!(
        arrow.points.iter().all(|point| !interior(*point)),
        "the arrow must not enter the hint box: {:?} in {:?}",
        arrow.points,
        (position, layout.bounds.size)
    );
}

#[test]
fn test_callout_draft_with_content_keeps_the_content_geometry() {
    let anchor = [100.0, 100.0];
    let head = [260.0, 20.0];
    let font_size = 24.0;
    let draft = TextDraft {
        placement: TextPlacement::Callout { anchor, head },
        content: "note".to_string(),
        editing: None,
        field_needs_reset: false,
    };

    let layout = inline_placement_layout(&draft, font_size).expect("the content lays out");
    let expected = layout_text("note", font_size).expect("the content lays out directly");
    assert_eq!(
        layout, expected,
        "a draft with content must keep its content box"
    );

    let geometry = callout_geometry_with_layout(anchor, head, &layout, font_size);
    let baseline = callout_geometry(anchor, head, "note", font_size).expect("the callout lays out");
    assert_eq!(
        geometry, baseline,
        "a draft with content must keep today's callout geometry"
    );
}
