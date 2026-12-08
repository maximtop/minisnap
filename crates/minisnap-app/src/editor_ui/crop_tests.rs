use super::*;

use egui::{Color32, Pos2, Rect, Shape, Vec2};
use minisnap_core::config::UploadDestination;
use minisnap_core::document::CropRect;

use crate::editor_state::{
    ActiveDraft, CROP_HANDLE_HIT_SIZE_PT, Corner, CropDraft, CropHit, EditorState, ToolKind,
    UploadStatus, ViewportTransform, crop_handle_side, crop_hit,
};
use crate::widgets::CROP_HANDLE_OUTLINE;

use super::super::fonts::configure_egui_fonts;
use super::super::paint::overlay_color;
use super::super::status::draw_canvas_status;
use super::super::test_helpers::{
    assert_points_close_with_context, crop_gesture, crop_setup, draw_editor_frame, editor_context,
    flatten_shapes, image_screen_rect, key_event, pointer_button, run_editor, run_editor_cursor,
    test_state,
};
use super::super::{EditorAction, draw_editor_ui};
use crate::document_texture::EditorTextures;

fn assert_points_close(actual: Pos2, expected: Pos2) {
    assert_points_close_with_context(actual, expected, "");
}

fn assert_rect_close(actual: Rect, expected: Rect) {
    assert_points_close(actual.min, expected.min);
    assert_points_close(actual.max, expected.max);
}

fn assert_rects_match(actual: &[Rect], expected: &[Rect], what: &str) {
    assert_eq!(actual.len(), expected.len(), "{what}: {actual:?}");
    for expected in expected {
        assert!(
            actual.iter().any(|rect| {
                (rect.min.x - expected.min.x).abs() < 0.01
                    && (rect.min.y - expected.min.y).abs() < 0.01
                    && (rect.max.x - expected.max.x).abs() < 0.01
                    && (rect.max.y - expected.max.y).abs() < 0.01
            }),
            "{what}: {actual:?} does not contain {expected:?}"
        );
    }
}

fn crop_screen_rect(crop: CropRect, transform: &ViewportTransform) -> Rect {
    let min = transform.image_to_screen([crop.x as f32, crop.y as f32]);
    let max =
        transform.image_to_screen([(crop.x + crop.width) as f32, (crop.y + crop.height) as f32]);
    Rect::from_two_pos(Pos2::from(min), Pos2::from(max))
}

fn crop_overlay_shapes(crop: CropRect, transform: &ViewportTransform) -> Vec<Shape> {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    let image = image_screen_rect(transform);
    let raw = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ctx, |ui| {
                let painter = ui.painter_at(image.intersect(ui.max_rect()));
                paint_crop_overlay(&painter, crop, transform);
            });
    });
    let mut flat = Vec::new();
    flatten_shapes(&raw, &mut flat);
    flat
}

fn dim_rects(shapes: &[Shape]) -> Vec<Rect> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(rect) if rect.fill == overlay_color(CROP_DIM) => Some(rect.rect),
            _ => None,
        })
        .collect()
}

fn grid_segments(shapes: &[Shape]) -> Vec<[Pos2; 2]> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::LineSegment { points, stroke } if stroke.color == overlay_color(CROP_GRID) => {
                Some(*points)
            }
            _ => None,
        })
        .collect()
}

fn handle_rects(shapes: &[Shape]) -> Vec<Rect> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(rect)
                if rect.fill == overlay_color(CROP_EDGE)
                    && rect.stroke.color == overlay_color(CROP_HANDLE_OUTLINE) =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .collect()
}

fn crop_edge_rects(shapes: &[Shape]) -> Vec<Rect> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Rect(rect)
                if rect.fill == Color32::TRANSPARENT
                    && rect.stroke.color == overlay_color(CROP_EDGE)
                    && (rect.stroke.width - CROP_EDGE_WIDTH).abs() < f32::EPSILON =>
            {
                Some(rect.rect)
            }
            _ => None,
        })
        .collect()
}

fn check_crop_overlay(crop: CropRect, transform: &ViewportTransform) {
    let shapes = crop_overlay_shapes(crop, transform);
    let image = image_screen_rect(transform);
    let selection = crop_screen_rect(crop, transform);

    let expected_bands: Vec<Rect> = [
        Rect::from_min_max(image.min, egui::pos2(image.max.x, selection.min.y)),
        Rect::from_min_max(egui::pos2(image.min.x, selection.max.y), image.max),
        Rect::from_min_max(
            egui::pos2(image.min.x, selection.min.y),
            egui::pos2(selection.min.x, selection.max.y),
        ),
        Rect::from_min_max(
            egui::pos2(selection.max.x, selection.min.y),
            egui::pos2(image.max.x, selection.max.y),
        ),
    ]
    .into_iter()
    .filter(|rect| rect.width() > 0.0 && rect.height() > 0.0)
    .collect();
    assert_rects_match(&dim_rects(&shapes), &expected_bands, "dim bands");
    for band in dim_rects(&shapes) {
        assert!(
            band.intersect(selection).area() <= 0.0,
            "the band {band:?} must stay outside the selection {selection:?}"
        );
    }

    let expected_grid = [
        [
            egui::pos2(selection.left() + selection.width() / 3.0, selection.top()),
            egui::pos2(
                selection.left() + selection.width() / 3.0,
                selection.bottom(),
            ),
        ],
        [
            egui::pos2(
                selection.left() + 2.0 * selection.width() / 3.0,
                selection.top(),
            ),
            egui::pos2(
                selection.left() + 2.0 * selection.width() / 3.0,
                selection.bottom(),
            ),
        ],
        [
            egui::pos2(selection.left(), selection.top() + selection.height() / 3.0),
            egui::pos2(
                selection.right(),
                selection.top() + selection.height() / 3.0,
            ),
        ],
        [
            egui::pos2(
                selection.left(),
                selection.top() + 2.0 * selection.height() / 3.0,
            ),
            egui::pos2(
                selection.right(),
                selection.top() + 2.0 * selection.height() / 3.0,
            ),
        ],
    ];
    let grid = grid_segments(&shapes);
    assert_eq!(grid.len(), expected_grid.len(), "thirds lines: {grid:?}");
    for expected in expected_grid {
        assert!(
            grid.iter().any(|segment| {
                (segment[0].x - expected[0].x).abs() < 0.01
                    && (segment[0].y - expected[0].y).abs() < 0.01
                    && (segment[1].x - expected[1].x).abs() < 0.01
                    && (segment[1].y - expected[1].y).abs() < 0.01
            }),
            "missing third line {expected:?} in {grid:?}"
        );
    }

    let side = crop_handle_side(selection.width(), selection.height());
    let expected_handles = [
        Rect::from_min_size(selection.min, Vec2::splat(side)),
        Rect::from_min_size(
            egui::pos2(selection.max.x - side, selection.min.y),
            Vec2::splat(side),
        ),
        Rect::from_min_size(
            egui::pos2(selection.min.x, selection.max.y - side),
            Vec2::splat(side),
        ),
        Rect::from_min_size(selection.max - Vec2::splat(side), Vec2::splat(side)),
    ];
    let handles = handle_rects(&shapes);
    assert_rects_match(&handles, &expected_handles, "corner handles");
    for handle in &handles {
        assert!(
            selection.contains_rect(*handle),
            "the handle {handle:?} must sit inside {selection:?}"
        );
        let flush_x = (handle.left() - selection.left()).abs() < 0.01
            || (handle.right() - selection.right()).abs() < 0.01;
        let flush_y = (handle.top() - selection.top()).abs() < 0.01
            || (handle.bottom() - selection.bottom()).abs() < 0.01;
        assert!(
            flush_x && flush_y,
            "the handle {handle:?} must touch its corner"
        );
    }

    let borders = crop_edge_rects(&shapes);
    assert_eq!(borders.len(), 1, "one border is expected: {borders:?}");
    assert_rect_close(borders[0], selection);
}

#[test]
fn test_crop_overlay_dims_only_the_outside_and_marks_thirds_and_corners() {
    let transform =
        ViewportTransform::new([0.0, 0.0], [900.0, 700.0], [200, 150], 1.0, [0.0, 0.0], 1.0);

    let reverse = CropDraft {
        anchor: [70.0, 60.0],
        current: [10.0, 20.0],
    };
    let reversed = reverse
        .to_crop_rect(200, 150)
        .expect("the reverse selection has a positive area");
    assert_eq!(
        reversed,
        CropRect {
            x: 10,
            y: 20,
            width: 60,
            height: 40,
        },
        "the reverse selection must normalize to its bounding rectangle"
    );
    check_crop_overlay(reversed, &transform);
    check_crop_overlay(
        CropRect {
            x: 0,
            y: 0,
            width: 60,
            height: 40,
        },
        &transform,
    );
    check_crop_overlay(
        CropRect {
            x: 140,
            y: 110,
            width: 60,
            height: 40,
        },
        &transform,
    );
    let double_zoom =
        ViewportTransform::new([0.0, 0.0], [900.0, 700.0], [200, 150], 2.0, [0.0, 0.0], 1.0);
    check_crop_overlay(
        CropRect {
            x: 10,
            y: 20,
            width: 60,
            height: 40,
        },
        &double_zoom,
    );
    check_crop_overlay(
        CropRect {
            x: 10,
            y: 20,
            width: 4,
            height: 3,
        },
        &transform,
    );

    let draft = CropDraft {
        anchor: [-20.0, -10.0],
        current: [40.0, 30.0],
    };
    let clamped = draft
        .to_crop_rect(200, 150)
        .expect("the partly off-image draft keeps its clamped area");
    assert_eq!(
        clamped,
        CropRect {
            x: 0,
            y: 0,
            width: 40,
            height: 30,
        }
    );
    let clamped_shapes = crop_overlay_shapes(clamped, &transform);
    let clamped_selection = crop_screen_rect(clamped, &transform);
    assert_points_close(clamped_selection.min, image_screen_rect(&transform).min);
    assert_eq!(
        handle_rects(&clamped_shapes).len(),
        4,
        "the clamped selection keeps its four handles"
    );

    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Crop);
    state.active_draft = Some(ActiveDraft::Crop { draft, drag: None });
    run_editor(&ctx, &mut state, Vec::new());
    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "40 × 30 px"),
        "the clamped selection must show its dimensions: {texts:?}"
    );

    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [10.0, 10.0],
            current: [10.0, 10.0],
        },
        drag: None,
    });
    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let mut flat = Vec::new();
    flatten_shapes(&shapes, &mut flat);
    assert!(
        dim_rects(&flat).is_empty(),
        "a zero-area draft must paint no dim bands"
    );
    assert!(
        grid_segments(&flat).is_empty(),
        "a zero-area draft must paint no thirds lines"
    );
    assert!(
        handle_rects(&flat).is_empty(),
        "a zero-area draft must paint no handles"
    );
    assert!(
        crop_edge_rects(&flat).is_empty(),
        "a zero-area draft must paint no selection border"
    );
    assert!(
        crate::test_support::widget_rect("crop_controls").is_none(),
        "a zero-area draft must show no crop strip"
    );
}

#[test]
fn test_crop_painted_handle_stays_inside_its_corner_hit_area() {
    let transform =
        ViewportTransform::new([0.0, 0.0], [900.0, 700.0], [200, 150], 1.0, [0.0, 0.0], 1.0);
    // 20 × 20 screen points, where the inside reach is smaller than 9 pt.
    let crop = CropRect {
        x: 10,
        y: 20,
        width: 20,
        height: 20,
    };
    let handles = handle_rects(&crop_overlay_shapes(crop, &transform));
    let corners = [
        Corner::TopLeft,
        Corner::TopRight,
        Corner::BottomLeft,
        Corner::BottomRight,
    ];
    assert_eq!(handles.len(), corners.len(), "four handles are expected");

    let points_per_pixel = transform.points_per_pixel();
    let steps = [0.0_f32, 0.25, 0.5, 0.75, 1.0];
    for (handle, corner) in handles.iter().zip(corners) {
        for x in steps {
            for y in steps {
                let point = Pos2::new(
                    handle.left() + handle.width() * x,
                    handle.top() + handle.height() * y,
                );
                let image = transform.screen_to_image([point.x, point.y]);
                assert_eq!(
                    crop_hit(Some(crop), image, points_per_pixel),
                    CropHit::Corner(corner),
                    "the painted handle {handle:?} must resize {corner:?} at {point:?}"
                );
            }
        }
    }
}

#[test]
fn test_crop_handle_drag_resizes_existing_selection() {
    let (ctx, mut state, transform, _) = crop_setup(
        CropRect {
            x: 40,
            y: 30,
            width: 80,
            height: 60,
        },
        1.0,
    );
    // The press lands inside the handle, 5 px up and left of the corner.
    let press = Pos2::from(transform.image_to_screen([115.0, 85.0]));
    let outside = Pos2::from(transform.image_to_screen([150.0, 110.0]));

    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
        ],
    );
    assert!(
        crop_gesture(&state).is_none(),
        "a press on the handle alone must not start the gesture"
    );
    assert_eq!(
        active_crop_rect(&state),
        Some(CropRect {
            x: 40,
            y: 30,
            width: 80,
            height: 60,
        }),
        "the press must leave the selection untouched"
    );

    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(outside)]);
    assert_eq!(
        active_crop_rect(&state),
        Some(CropRect {
            x: 40,
            y: 30,
            width: 115,
            height: 85,
        }),
        "the first move must move the corner by the pointer delta, not jump to it"
    );
    assert!(
        crop_gesture(&state).is_some(),
        "the drag must still be in flight"
    );

    let release = Pos2::from(transform.image_to_screen([140.0, 100.0]));
    let released = Some(CropRect {
        x: 40,
        y: 30,
        width: 105,
        height: 75,
    });
    run_editor(&ctx, &mut state, vec![pointer_button(release, false)]);
    assert_eq!(
        active_crop_rect(&state),
        released,
        "the release must apply its own final position"
    );
    assert!(
        crop_gesture(&state).is_none(),
        "the release ends the gesture"
    );
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Crop { .. })),
        "the resized selection stays available to Enter and Crop"
    );
}

#[test]
fn test_crop_release_position_wins_over_a_later_move_in_the_same_frame() {
    let (ctx, mut state, transform, _) = crop_setup(
        CropRect {
            x: 40,
            y: 30,
            width: 80,
            height: 60,
        },
        1.0,
    );
    let corner = Pos2::from(transform.image_to_screen([120.0, 90.0]));
    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(corner),
            pointer_button(corner, true),
        ],
    );
    let first = Pos2::from(transform.image_to_screen([130.0, 100.0]));
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(first)]);

    let release = Pos2::from(transform.image_to_screen([140.0, 100.0]));
    let later = Pos2::from(transform.image_to_screen([160.0, 130.0]));
    run_editor(
        &ctx,
        &mut state,
        vec![
            pointer_button(release, false),
            egui::Event::PointerMoved(later),
        ],
    );
    assert_eq!(
        active_crop_rect(&state),
        Some(CropRect {
            x: 40,
            y: 30,
            width: 100,
            height: 70,
        }),
        "the release position ends the crop, not a later move in the same frame"
    );
    assert!(
        crop_gesture(&state).is_none(),
        "the release ends the gesture"
    );
}

#[test]
fn test_crop_controls_placement_avoids_bottom_handles() {
    let canvas = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(900.0, 600.0));
    let strip = egui::vec2(200.0, 40.0);
    let bottom = canvas.bottom() - CROP_INSET;

    assert_eq!(
        crop_controls_placement(
            Rect::from_min_max(Pos2::new(100.0, 100.0), Pos2::new(400.0, 300.0)),
            Some(strip),
            canvas,
            bottom,
        ),
        CropControlsPlacement::Bottom,
        "a selection far above the strip keeps the bottom placement"
    );
    assert_eq!(
        crop_controls_placement(
            Rect::from_min_max(Pos2::new(300.0, 200.0), Pos2::new(500.0, 560.0)),
            Some(strip),
            canvas,
            bottom,
        ),
        CropControlsPlacement::Top,
        "a bottom handle under the strip moves it to the top"
    );
    assert_eq!(
        crop_controls_placement(
            Rect::from_min_max(Pos2::new(300.0, 200.0), Pos2::new(500.0, 594.0)),
            Some(strip),
            canvas,
            bottom,
        ),
        CropControlsPlacement::Top,
        "a bottom handle square that only touches the strip still moves it"
    );
    assert_eq!(
        crop_controls_placement(
            Rect::from_min_max(Pos2::new(300.0, 20.0), Pos2::new(500.0, 580.0)),
            Some(strip),
            canvas,
            bottom,
        ),
        CropControlsPlacement::Bottom,
        "a selection tall enough to reach both placements keeps the bottom"
    );
    assert_eq!(
        crop_controls_placement(
            Rect::from_min_max(Pos2::new(300.0, 200.0), Pos2::new(500.0, 560.0)),
            None,
            canvas,
            bottom,
        ),
        CropControlsPlacement::Bottom,
        "without a previous strip size the bottom placement is kept"
    );
}

#[test]
fn test_crop_strip_moves_top_when_it_covers_the_bottom_handle() {
    let (ctx, mut state, transform, canvas) = crop_setup(
        CropRect {
            x: 80,
            y: 100,
            width: 40,
            height: 50,
        },
        // Zoom so the image bottom sits under the bottom strip.
        7.2,
    );
    let selection = crop_screen_rect(
        active_crop_rect(&state).expect("the selection exists"),
        &transform,
    );
    let strip =
        crate::test_support::widget_rect("crop_controls").expect("the crop strip is painted");
    let bottom_right = Rect::from_center_size(
        selection.right_bottom(),
        egui::vec2(CROP_HANDLE_HIT_SIZE_PT, CROP_HANDLE_HIT_SIZE_PT),
    );
    let bottom_left = Rect::from_center_size(
        selection.left_bottom(),
        egui::vec2(CROP_HANDLE_HIT_SIZE_PT, CROP_HANDLE_HIT_SIZE_PT),
    );
    assert!(
        !strip.intersects(bottom_right) && !strip.intersects(bottom_left),
        "the strip {strip:?} must not cover the bottom handles of {selection:?}"
    );
    assert!(
        (strip.top() - (canvas.top() + CROP_INSET)).abs() < 1.0,
        "the strip {strip:?} must move to the top of {canvas:?}"
    );

    let corner = Pos2::from(transform.image_to_screen([120.0, 150.0]));
    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(corner),
            pointer_button(corner, true),
        ],
    );
    let target = Pos2::from(transform.image_to_screen([100.0, 140.0]));
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(target)]);
    assert_eq!(
        active_crop_rect(&state),
        Some(CropRect {
            x: 80,
            y: 100,
            width: 20,
            height: 40,
        }),
        "a drag from the bottom-right handle must resize the selection"
    );

    run_editor(&ctx, &mut state, vec![pointer_button(target, false)]);
    assert!(
        crop_gesture(&state).is_none(),
        "the release ends the gesture"
    );
}

#[test]
fn test_crop_drag_stops_following_the_pointer_while_space_pans() {
    let (ctx, mut state, transform, _) = crop_setup(
        CropRect {
            x: 40,
            y: 30,
            width: 80,
            height: 60,
        },
        1.0,
    );
    let press = Pos2::from(transform.image_to_screen([80.0, 60.0]));
    let moved = Pos2::from(transform.image_to_screen([90.0, 70.0]));

    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
        ],
    );
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(moved)]);
    let moving = Some(CropRect {
        x: 50,
        y: 40,
        width: 80,
        height: 60,
    });
    assert_eq!(
        active_crop_rect(&state),
        moving,
        "the drag moves the selection"
    );
    assert!(
        crop_gesture(&state).is_some(),
        "the move gesture is in flight"
    );

    run_editor(
        &ctx,
        &mut state,
        vec![egui::Event::Key {
            key: egui::Key::Space,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::default(),
        }],
    );
    assert!(
        crop_gesture(&state).is_none(),
        "Space takes over the drag to pan"
    );

    let far = Pos2::from(transform.image_to_screen([150.0, 130.0]));
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(far)]);
    assert_eq!(
        active_crop_rect(&state),
        moving,
        "the selection stays put while Space pans"
    );
}

#[test]
fn test_crop_cursor_matches_hover_and_stays_fixed_during_drag() {
    let (ctx, mut state, transform, _) = crop_setup(
        CropRect {
            x: 40,
            y: 30,
            width: 80,
            height: 60,
        },
        1.0,
    );
    let screen = |point: [f32; 2]| Pos2::from(transform.image_to_screen(point));
    let hover = |ctx: &egui::Context, state: &mut EditorState, point: [f32; 2]| {
        run_editor_cursor(ctx, state, vec![egui::Event::PointerMoved(screen(point))])
    };

    assert_eq!(
        hover(&ctx, &mut state, [40.0, 30.0]),
        egui::CursorIcon::ResizeNwSe,
        "the top-left handle resizes both axes"
    );
    assert_eq!(
        hover(&ctx, &mut state, [120.0, 90.0]),
        egui::CursorIcon::ResizeNwSe,
        "the bottom-right handle resizes both axes"
    );
    assert_eq!(
        hover(&ctx, &mut state, [120.0, 30.0]),
        egui::CursorIcon::ResizeNeSw,
        "the top-right handle resizes both axes"
    );
    assert_eq!(
        hover(&ctx, &mut state, [40.0, 90.0]),
        egui::CursorIcon::ResizeNeSw,
        "the bottom-left handle resizes both axes"
    );
    assert_eq!(
        hover(&ctx, &mut state, [80.0, 60.0]),
        egui::CursorIcon::Move,
        "the interior moves the selection"
    );
    assert_eq!(
        hover(&ctx, &mut state, [10.0, 10.0]),
        egui::CursorIcon::Default,
        "outside the selection keeps the default cursor"
    );

    let corner = screen([120.0, 30.0]);
    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(corner),
            pointer_button(corner, true),
        ],
    );
    let crossed = screen([20.0, 30.0]);
    assert_eq!(
        run_editor_cursor(&ctx, &mut state, vec![egui::Event::PointerMoved(crossed)]),
        egui::CursorIcon::ResizeNeSw,
        "the drag keeps the cursor of the handle it started on after crossing an axis"
    );
    let further = screen([10.0, 20.0]);
    assert_eq!(
        run_editor_cursor(&ctx, &mut state, vec![egui::Event::PointerMoved(further)]),
        egui::CursorIcon::ResizeNeSw,
        "the drag keeps its cursor while it leaves the handle"
    );

    assert_eq!(
        run_editor_cursor(&ctx, &mut state, vec![pointer_button(further, false)]),
        egui::CursorIcon::ResizeNwSe,
        "the release frame shows the cursor under the release, not the default"
    );
    run_editor(&ctx, &mut state, Vec::new());
    assert_eq!(
        hover(&ctx, &mut state, [10.0, 20.0]),
        egui::CursorIcon::ResizeNwSe,
        "after the release the hover matches the flipped selection"
    );
}

#[test]
fn test_crop_drag_shows_pixel_dimensions_and_buttons_apply_or_cancel() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    crate::test_support::click_widget(&ctx, "tool_crop", |ctx| draw_editor_frame(ctx, &mut state));
    assert_eq!(
        state.active_tool,
        ToolKind::Crop,
        "clicking the Crop icon must select the crop tool"
    );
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
    let press = Pos2::from(transform.image_to_screen([0.0, 10.0]));
    let begin = Pos2::from(transform.image_to_screen([10.0, 20.0]));
    let finish = Pos2::from(transform.image_to_screen([70.0, 60.0]));

    run_editor(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(press),
            pointer_button(press, true),
        ],
    );
    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(begin)]);
    match &state.active_draft {
        Some(ActiveDraft::Crop { draft, .. }) => {
            assert!((draft.anchor[0] - 0.0).abs() < 0.01);
            assert!((draft.anchor[1] - 10.0).abs() < 0.01);
        }
        other => panic!("the drag must start a crop draft at the first move, got {other:?}"),
    }

    run_editor(&ctx, &mut state, vec![egui::Event::PointerMoved(finish)]);
    run_editor(&ctx, &mut state, Vec::new());
    run_editor(&ctx, &mut state, Vec::new());

    let texts = crate::test_support::frame_texts(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    assert!(
        texts.iter().any(|text| text == "70 × 50 px"),
        "the drag must show its pixel dimensions while held: {texts:?}"
    );
    assert_eq!(
        crate::test_support::widget_enabled("crop_cancel"),
        Some(true),
        "Cancel must be enabled during the drag"
    );
    assert_eq!(
        crate::test_support::widget_enabled("crop_apply"),
        Some(true),
        "Crop must be enabled during the drag"
    );
    let strip =
        crate::test_support::widget_rect("crop_controls").expect("the crop strip is painted");
    assert!(
        canvas.contains_rect(strip),
        "the strip {strip:?} must sit inside {canvas:?}"
    );
    assert!(
        (strip.center().x - canvas.center().x).abs() < 1.0,
        "the strip {strip:?} must be centred in {canvas:?}"
    );
    assert!(
        (strip.bottom() - (canvas.bottom() - CROP_INSET)).abs() < 1.0,
        "the strip {strip:?} must sit {CROP_INSET} points above the canvas bottom"
    );
    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let mut flat = Vec::new();
    flatten_shapes(&shapes, &mut flat);
    assert!(
        !dim_rects(&flat).is_empty(),
        "the overlay must dim the outside during the drag"
    );

    run_editor(&ctx, &mut state, vec![pointer_button(finish, false)]);
    run_editor(&ctx, &mut state, Vec::new());
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Crop { .. })),
        "releasing the pointer must keep the crop draft"
    );
    assert!(
        crate::test_support::widget_rect("crop_controls").is_some(),
        "the strip must stay after the drop"
    );
    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let mut flat = Vec::new();
    flatten_shapes(&shapes, &mut flat);
    assert!(
        !dim_rects(&flat).is_empty(),
        "the overlay must stay after the drop"
    );

    let revision = state.texture_key().revision;
    let action = crate::test_support::click_widget(&ctx, "crop_apply", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert_eq!(action, EditorAction::None);
    assert!(state.active_draft.is_none(), "Crop applies the draft");
    assert_eq!((state.document.width(), state.document.height()), (70, 50));
    assert_eq!(state.texture_key().revision, revision + 1);

    {
        let mut cancelled = test_state(200, 150);
        cancelled.select_tool(ToolKind::Crop);
        cancelled.active_draft = Some(ActiveDraft::Crop {
            draft: CropDraft {
                anchor: [10.0, 20.0],
                current: [70.0, 60.0],
            },
            drag: None,
        });
        let revision = cancelled.texture_key().revision;
        run_editor(&ctx, &mut cancelled, Vec::new());
        crate::test_support::click_widget(&ctx, "crop_cancel", |ctx| {
            draw_editor_frame(ctx, &mut cancelled)
        });
        assert!(cancelled.active_draft.is_none(), "Cancel drops the draft");
        assert_eq!(cancelled.texture_key().revision, revision);
        assert_eq!(
            (cancelled.document.width(), cancelled.document.height()),
            (200, 150)
        );
    }

    {
        let mut escaped = test_state(200, 150);
        escaped.select_tool(ToolKind::Crop);
        escaped.active_draft = Some(ActiveDraft::Crop {
            draft: CropDraft {
                anchor: [10.0, 20.0],
                current: [70.0, 60.0],
            },
            drag: None,
        });
        let revision = escaped.texture_key().revision;
        run_editor(&ctx, &mut escaped, Vec::new());
        run_editor(
            &ctx,
            &mut escaped,
            vec![key_event(egui::Key::Escape, egui::Modifiers::default())],
        );
        assert!(escaped.active_draft.is_none(), "Esc drops the draft");
        assert_eq!(escaped.texture_key().revision, revision);
    }

    {
        let mut cropped = test_state(200, 150);
        cropped.select_tool(ToolKind::Crop);
        cropped.active_draft = Some(ActiveDraft::Crop {
            draft: CropDraft {
                anchor: [10.0, 20.0],
                current: [70.0, 60.0],
            },
            drag: None,
        });
        let revision = cropped.texture_key().revision;
        run_editor(&ctx, &mut cropped, Vec::new());
        run_editor(
            &ctx,
            &mut cropped,
            vec![key_event(egui::Key::Enter, egui::Modifiers::default())],
        );
        assert!(
            cropped.active_draft.is_none(),
            "Enter applies and drops the draft"
        );
        assert_eq!(
            (cropped.document.width(), cropped.document.height()),
            (60, 40)
        );
        assert_eq!(cropped.texture_key().revision, revision + 1);
    }

    {
        let mut empty = test_state(200, 150);
        empty.select_tool(ToolKind::Crop);
        empty.active_draft = Some(ActiveDraft::Crop {
            draft: CropDraft {
                anchor: [10.0, 10.0],
                current: [10.0, 10.0],
            },
            drag: None,
        });
        let revision = empty.texture_key().revision;
        run_editor(&ctx, &mut empty, Vec::new());
        run_editor(
            &ctx,
            &mut empty,
            vec![key_event(egui::Key::Enter, egui::Modifiers::default())],
        );
        assert!(
            empty.active_draft.is_none(),
            "Enter removes a zero-area draft"
        );
        assert_eq!(
            (empty.document.width(), empty.document.height()),
            (200, 150)
        );
        assert_eq!(empty.texture_key().revision, revision);
    }
}

#[test]
fn test_crop_actions_and_upload_status_are_both_reachable() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    state.select_tool(ToolKind::Crop);
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [10.0, 20.0],
            current: [70.0, 60.0],
        },
        drag: None,
    });
    state.apply_upload_status(UploadStatus::Problem {
        message: "Upload failed".to_string(),
        retry: Some(UploadDestination::Sftp),
    });

    run_editor(&ctx, &mut state, Vec::new());
    run_editor(&ctx, &mut state, Vec::new());
    run_editor(&ctx, &mut state, Vec::new());

    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let strip =
        crate::test_support::widget_rect("crop_controls").expect("the crop strip is painted");
    let status =
        crate::test_support::widget_rect("canvas_status").expect("the status frame is painted");
    assert!(
        canvas.contains_rect(strip),
        "the crop strip {strip:?} must sit inside {canvas:?}"
    );
    assert!(
        canvas.contains_rect(status),
        "the status {status:?} must sit inside {canvas:?}"
    );
    assert!(
        !strip.intersects(status),
        "the crop strip {strip:?} and the status {status:?} must not overlap"
    );

    crate::test_support::click_widget(&ctx, "crop_cancel", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert!(
        state.active_draft.is_none(),
        "Cancel must remove the crop draft"
    );
    assert!(
        state.upload_status.is_some(),
        "Cancel must leave the upload problem alone"
    );

    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [10.0, 20.0],
            current: [70.0, 60.0],
        },
        drag: None,
    });
    run_editor(&ctx, &mut state, Vec::new());
    let action = crate::test_support::click_widget(&ctx, "retry_upload", |ctx| {
        draw_editor_frame(ctx, &mut state)
    });
    assert_eq!(action, EditorAction::RetryUpload);
    assert!(
        matches!(state.active_draft, Some(ActiveDraft::Crop { .. })),
        "Retry must leave the crop draft alone"
    );
}

#[test]
fn test_short_window_keeps_crop_strip_above_canvas_status() {
    let ctx = editor_context();
    let mut state = test_state(400, 300);
    state.select_tool(ToolKind::Crop);
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [10.0, 20.0],
            current: [70.0, 60.0],
        },
        drag: None,
    });
    state.apply_upload_status(UploadStatus::Problem {
        message: "The upload failed because the server refused the connection and the saved \
                  password may be wrong; check the network and try again."
            .to_string(),
        retry: Some(UploadDestination::Sftp),
    });

    let screen = [900.0, 260.0];
    let mut draw = |ctx: &egui::Context| {
        let _ = draw_editor_ui(
            ctx,
            &mut state,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            2.0,
            UploadDestination::Sftp,
        );
    };
    for _ in 0..3 {
        crate::test_support::run_frame_with_screen(&ctx, screen, Vec::new(), &mut draw);
    }

    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let status =
        crate::test_support::widget_rect("canvas_status").expect("the status frame is painted");
    let strip =
        crate::test_support::widget_rect("crop_controls").expect("the crop strip is painted");

    assert!(
        canvas.contains_rect(status),
        "the status {status:?} must sit inside {canvas:?}"
    );
    assert!(
        canvas.contains_rect(strip),
        "the crop strip {strip:?} must sit inside {canvas:?}"
    );
    assert!(
        strip.bottom() <= status.top() + 0.5,
        "the crop strip {strip:?} must sit above the status {status:?}"
    );
    assert!(
        !status.intersects(strip),
        "the status {status:?} and the crop strip {strip:?} must not overlap"
    );

    let retry =
        crate::test_support::widget_rect("retry_upload").expect("Retry is recorded in the status");
    let dismiss = crate::test_support::widget_rect("dismiss_status")
        .expect("Dismiss is recorded in the status");
    assert!(
        status.contains_rect(retry) && status.contains_rect(dismiss),
        "Retry {retry:?} and Dismiss {dismiss:?} must stay inside {status:?}"
    );

    let cancel =
        crate::test_support::widget_rect("crop_cancel").expect("Cancel is recorded in the strip");
    let apply =
        crate::test_support::widget_rect("crop_apply").expect("Crop is recorded in the strip");
    assert!(
        strip.contains_rect(cancel) && strip.contains_rect(apply),
        "Cancel {cancel:?} and Crop {apply:?} must stay inside {strip:?}"
    );
}

#[test]
fn test_crop_strip_centres_label_and_buttons() {
    let canvas = Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 600.0));
    for (width, height) in [(9_u32, 9_u32), (10_000, 10_000)] {
        let ctx = editor_context();
        let mut state = test_state(1200, 1200);
        let crop = CropRect {
            x: 0,
            y: 0,
            width,
            height,
        };
        let mut draw = |ctx: &egui::Context| {
            let selection = Rect::from_min_size(Pos2::ZERO, egui::vec2(1.0, 1.0));
            draw_crop_controls(ctx, canvas, selection, crop, &mut state, None);
        };
        for _ in 0..3 {
            crate::test_support::run_frame(&ctx, Vec::new(), &mut draw);
        }

        let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), &mut draw);
        let mut flat = Vec::new();
        flatten_shapes(&shapes, &mut flat);
        let label = format!("{width} × {height} px");
        let size = flat
            .iter()
            .find_map(|shape| match shape {
                Shape::Text(text) if text.galley.text() == label => {
                    Some(Rect::from_min_size(text.pos, text.galley.size()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("the size label `{label}` must be painted"));
        let strip =
            crate::test_support::widget_rect("crop_controls").expect("the crop strip is painted");
        let cancel = crate::test_support::widget_rect("crop_cancel").expect("Cancel is painted");
        let apply = crate::test_support::widget_rect("crop_apply").expect("Crop is painted");

        let frame = egui::Frame::popup(&ctx.style()).inner_margin(CROP_PADDING);
        let margin = frame.total_margin();
        let content = Rect::from_min_max(
            strip.min + egui::vec2(margin.left, margin.top),
            strip.max - egui::vec2(margin.right, margin.bottom),
        );
        assert!(
            (size.left() - content.left()).abs() <= 0.5,
            "the size label {size:?} must sit at the left padding of {content:?}"
        );
        assert!(
            (size.center().y - cancel.center().y).abs() <= 0.5,
            "the size label {size:?} must centre on Cancel {cancel:?}"
        );
        assert!(
            (size.center().y - apply.center().y).abs() <= 0.5,
            "the size label {size:?} must centre on Crop {apply:?}"
        );
        for button in [cancel, apply] {
            assert!(
                (button.top() - content.top()).abs() <= 0.5,
                "the button {button:?} must keep the top padding of {content:?}"
            );
            assert!(
                (content.bottom() - button.bottom()).abs() <= 0.5,
                "the button {button:?} must keep the bottom padding of {content:?}"
            );
        }
        assert!(
            (apply.right() - content.right()).abs() <= 0.5,
            "Crop {apply:?} must keep the right padding of {content:?}"
        );
        assert!(
            (cancel.left() - size.right() - CROP_CONTROL_GAP).abs() <= 0.5,
            "Cancel {cancel:?} must keep the gap from the label {size:?}"
        );
        assert!(
            (apply.left() - cancel.right() - CROP_CONTROL_GAP).abs() <= 0.5,
            "Crop {apply:?} must keep the gap from Cancel {cancel:?}"
        );
    }
}

#[test]
fn test_new_crop_selection_clears_a_long_status_on_the_first_frame() {
    let ctx = editor_context();
    let mut state = test_state(400, 300);
    state.apply_upload_status(UploadStatus::Problem {
        message: "The upload failed because the server refused the connection. ".repeat(30),
        retry: Some(UploadDestination::Sftp),
    });
    let screen = [480.0, 360.0];
    {
        let mut draw = |ctx: &egui::Context| {
            let _ = draw_editor_ui(
                ctx,
                &mut state,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                2.0,
                UploadDestination::Sftp,
            );
        };
        for _ in 0..3 {
            crate::test_support::run_frame_with_screen(&ctx, screen, Vec::new(), &mut draw);
        }
    }
    state.select_tool(ToolKind::Crop);
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [10.0, 20.0],
            current: [70.0, 60.0],
        },
        drag: None,
    });
    {
        let mut draw = |ctx: &egui::Context| {
            let _ = draw_editor_ui(
                ctx,
                &mut state,
                &EditorTextures::placeholder(egui::TextureId::Managed(0)),
                2.0,
                UploadDestination::Sftp,
            );
        };
        crate::test_support::run_frame_with_screen(&ctx, screen, Vec::new(), &mut draw);
    }

    let status =
        crate::test_support::widget_rect("canvas_status").expect("the status frame is painted");
    let strip =
        crate::test_support::widget_rect("crop_controls").expect("the crop strip is painted");
    assert!(
        !strip.intersects(status),
        "the first crop frame {strip:?} must not overlap the status {status:?}"
    );
    assert!(
        strip.bottom() <= status.top() - CROP_STATUS_GAP + 0.5,
        "the crop strip {strip:?} must keep {CROP_STATUS_GAP} above the status {status:?}"
    );
}

#[test]
fn test_crop_strip_height_matches_the_painted_crop_strip() {
    let canvas = Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 600.0));
    let ctx = editor_context();
    let mut state = test_state(1200, 1200);
    let crop = CropRect {
        x: 0,
        y: 0,
        width: 400,
        height: 300,
    };
    let mut draw = |ctx: &egui::Context| {
        let selection = Rect::from_min_size(Pos2::ZERO, egui::vec2(1.0, 1.0));
        draw_crop_controls(ctx, canvas, selection, crop, &mut state, None);
    };
    for _ in 0..3 {
        crate::test_support::run_frame(&ctx, Vec::new(), &mut draw);
    }

    let strip =
        crate::test_support::widget_rect("crop_controls").expect("the crop strip is painted");
    let expected = crop_strip_height(&ctx.style());
    assert!(
        (strip.height() - expected).abs() <= 0.5,
        "the painted strip height {} must match the reserved height {expected}",
        strip.height()
    );
}

#[test]
fn test_crop_strip_and_status_fill_a_short_canvas_with_the_reserve() {
    let canvas = Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 200.0));
    let ctx = editor_context();
    let mut state = test_state(400, 300);
    state.select_tool(ToolKind::Crop);
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [10.0, 20.0],
            current: [70.0, 60.0],
        },
        drag: None,
    });
    state.apply_upload_status(UploadStatus::Problem {
        message: "The upload failed because the server refused the connection. ".repeat(30),
        retry: Some(UploadDestination::Sftp),
    });
    let now = std::time::Instant::now();
    let crop = CropRect {
        x: 10,
        y: 20,
        width: 60,
        height: 40,
    };
    let selection = Rect::from_min_size(egui::pos2(400.0, 120.0), egui::vec2(100.0, 60.0));

    // Status first, its rect handed to the strip, as `draw_editor_ui` does.
    let mut draw = |ctx: &egui::Context| {
        let mut action = EditorAction::None;
        let status = draw_canvas_status(ctx, &mut state, canvas, now, &mut action);
        draw_crop_controls(ctx, canvas, selection, crop, &mut state, status);
    };
    for _ in 0..3 {
        crate::test_support::run_frame(&ctx, Vec::new(), &mut draw);
    }

    let status =
        crate::test_support::widget_rect("canvas_status").expect("the status frame is painted");
    let strip =
        crate::test_support::widget_rect("crop_controls").expect("the crop strip is painted");
    let reserve = crop_strip_height(&ctx.style()) + CROP_STATUS_GAP;
    assert!(
        (status.top() - (canvas.top() + reserve)).abs() <= 0.5,
        "the clamped status {status:?} must start one crop reserve below the canvas top"
    );
    assert!(
        (strip.top() - canvas.top()).abs() <= 0.5,
        "the crop strip {strip:?} must start at the canvas top under the reserve"
    );
    assert!(
        (strip.bottom() - (status.top() - CROP_STATUS_GAP)).abs() <= 0.5,
        "the crop strip {strip:?} must keep {CROP_STATUS_GAP} above the status {status:?}"
    );
}

fn crop_strip_repaint_delay(
    ctx: &egui::Context,
    state: &mut EditorState,
    canvas: Rect,
    crop: CropRect,
) -> std::time::Duration {
    let selection = Rect::from_min_size(Pos2::ZERO, egui::vec2(1.0, 1.0));
    crate::test_support::frame_repaint_delay(ctx, |ctx| {
        draw_crop_controls(ctx, canvas, selection, crop, state, None);
    })
}

#[test]
fn test_crop_strip_size_change_requests_an_immediate_repaint() {
    let canvas = Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 600.0));
    let ctx = editor_context();
    ctx.style_mut(|style| style.animation_time = 0.0);
    let mut state = test_state(1200, 1200);

    let short = CropRect {
        x: 0,
        y: 0,
        width: 9,
        height: 9,
    };
    let long = CropRect {
        x: 0,
        y: 0,
        width: 1000,
        height: 1000,
    };

    let mut delay = crop_strip_repaint_delay(&ctx, &mut state, canvas, short);
    let mut warm_frames = 0;
    while delay.is_zero() && warm_frames < 8 {
        delay = crop_strip_repaint_delay(&ctx, &mut state, canvas, short);
        warm_frames += 1;
    }
    assert!(
        !delay.is_zero(),
        "a settled crop strip must not keep asking for immediate repaints"
    );
    let short_rect =
        crate::test_support::widget_rect("crop_controls").expect("the short strip is painted");

    let delay = crop_strip_repaint_delay(&ctx, &mut state, canvas, long);
    let long_rect =
        crate::test_support::widget_rect("crop_controls").expect("the long strip is painted");
    assert_ne!(
        short_rect.size(),
        long_rect.size(),
        "the longer size label must paint a different strip width"
    );
    assert_eq!(
        delay,
        std::time::Duration::ZERO,
        "a painted size change must request an immediate repaint"
    );

    crop_strip_repaint_delay(&ctx, &mut state, canvas, long);
    let aligned =
        crate::test_support::widget_rect("crop_controls").expect("the next frame paints the strip");
    assert!(
        (aligned.center().x - canvas.center().x).abs() < 1.0,
        "the next frame {aligned:?} must centre the new strip in {canvas:?}"
    );
    assert!(
        (aligned.bottom() - (canvas.bottom() - CROP_INSET)).abs() < 1.0,
        "the next frame {aligned:?} must sit above the canvas bottom"
    );

    let mut delay = crop_strip_repaint_delay(&ctx, &mut state, canvas, long);
    let mut settled_frames = 0;
    while delay.is_zero() && settled_frames < 8 {
        delay = crop_strip_repaint_delay(&ctx, &mut state, canvas, long);
        settled_frames += 1;
    }
    assert!(
        !delay.is_zero(),
        "the settled crop strip must not keep asking for immediate repaints"
    );
}
