use super::*;

use egui::{Color32, Pos2, Shape, Stroke};
use image::{Rgba, RgbaImage};
use minisnap_core::document::{Annotation, AnnotationRect, EditCommand, ImageDocument};
use minisnap_core::render::{
    ARROW_OUTLINE_WIDTH, ARROW_TRIANGLES, HIGHLIGHT_ALPHA, arrow_edge_pass_width, callout_geometry,
    compute_arrow_geometry, egui_text_size, ellipse_contour, flatten_document, layout_text,
    measure_text_box, rotate_about, text_edge_reach, text_line_height,
};

use crate::editor_state::{
    ActiveDraft, EditorState, HighlightDraft, SelectedItem, TEXT_ROTATION_HANDLE_OFFSET_POINTS,
    ViewportTransform,
};

use super::super::fonts::{annotation_font, configure_egui_fonts};
use super::super::test_helpers::{
    add_test_arrow, add_test_text, annotation_position, draw_editor_frame, editor_context,
    flatten_shapes, run_frame, settled_canvas_transform, swatch_ink, test_arrow, test_state,
    test_text, text_centre, text_shapes,
};

/// Yellow highlight ink and the translucent painter color it produces.
fn highlight_ink() -> ([u8; 4], Color32) {
    let ink = swatch_ink("Yellow");
    (
        ink,
        Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], HIGHLIGHT_ALPHA),
    )
}

/// Text shapes painted by one direct `paint_text` call, with the transform
/// the call used.
fn paint_text_shapes(ink: [u8; 4]) -> (ViewportTransform, Vec<egui::epaint::TextShape>) {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    let transform =
        ViewportTransform::new([0.0, 0.0], [900.0, 700.0], [120, 80], 1.0, [0.0, 0.0], 2.0);

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_text(
                ui.painter(),
                &transform,
                [10.0, 10.0],
                "Hello",
                ink,
                24.0,
                0.0,
            );
        });
    });
    let texts = shapes
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => Some(text),
            _ => None,
        })
        .collect();

    (transform, texts)
}

#[test]
fn test_paint_text_paints_the_edge_ring_before_the_ink() {
    let ink = swatch_ink("Black");
    let (transform, texts) = paint_text_shapes(ink);
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let layout = layout_text("Hello", 24.0).expect("the bundled font loads");
    let drawable: Vec<_> = layout
        .glyphs
        .iter()
        .filter(|glyph| {
            glyph
                .display_char
                .is_some_and(|character| !character.is_whitespace())
        })
        .collect();
    assert_eq!(drawable.len(), 5, "Hello has five ink glyphs");

    let ink_positions: Vec<usize> = texts
        .iter()
        .enumerate()
        .filter(|(_, text)| text.override_text_color == Some(ink_color))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        ink_positions.len(),
        drawable.len(),
        "every glyph gets one ink shape: {ink_positions:?}"
    );
    assert_eq!(
        ink_positions[0],
        drawable.len() * TEXT_EDGE_RING_STEPS,
        "every edge copy of every glyph is painted before the first ink glyph"
    );
    assert!(
        ink_positions.windows(2).all(|pair| pair[1] == pair[0] + 1),
        "the ink glyphs form one run after the edge rings: {ink_positions:?}"
    );
    assert_eq!(
        texts
            .iter()
            .filter(|text| text.override_text_color == Some(ink_color))
            .map(|text| text.galley.text().to_owned())
            .collect::<String>(),
        "Hello",
        "the ink glyphs follow the source characters"
    );

    let size = (egui_text_size(24.0) * transform.points_per_pixel()).max(1.0);
    let reach = text_edge_reach(24.0) * transform.points_per_pixel();
    let ink_origins: Vec<Pos2> = ink_positions
        .iter()
        .map(|index| texts[*index].pos)
        .collect();
    let edge = &texts[..ink_positions[0]];
    assert_eq!(
        edge.len(),
        drawable.len() * TEXT_EDGE_RING_STEPS,
        "each glyph keeps the full edge ring"
    );

    for text in edge {
        assert_eq!(
            text.override_text_color,
            Some(Color32::WHITE),
            "a dark ink must take a white edge"
        );
        assert_eq!(
            text.galley.job.sections[0].format.font_id,
            annotation_font(size),
            "every galley must be laid out at the scaled font size in the annotation family"
        );
        let (index, distance) = ink_origins
            .iter()
            .enumerate()
            .map(|(index, origin)| (index, (text.pos - *origin).length()))
            .fold((0, f32::INFINITY), |best, next| {
                if next.1 < best.1 { next } else { best }
            });
        assert!(
            (distance - reach).abs() < 1e-3,
            "an edge copy of glyph {index} sits {distance} points from its origin, expected {reach}"
        );
        assert!(
            !ink_origins.contains(&text.pos),
            "the edge copies must not sit on the ink origin"
        );
    }
}

#[test]
fn test_paint_text_uses_a_dark_edge_for_light_ink() {
    let ink = swatch_ink("Yellow");
    let (_, texts) = paint_text_shapes(ink);
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let ink_count = texts
        .iter()
        .filter(|text| text.override_text_color == Some(ink_color))
        .count();
    assert_eq!(ink_count, 5, "Hello paints five ink glyphs");
    let ink_start = texts.len() - ink_count;

    assert!(ink_start > 0, "the edge ring is painted before the ink");
    for text in &texts[..ink_start] {
        assert_eq!(
            text.override_text_color,
            Some(Color32::from_rgb(20, 22, 24)),
            "a light ink must take a near-black edge"
        );
    }
}

#[test]
fn test_rotated_label_paints_every_glyph_with_its_position() {
    let ctx = editor_context();
    let mut state = test_state(200, 200);
    let annotation = test_text([140.0, 60.0], "abcd", std::f32::consts::PI);
    let ink = match &annotation {
        Annotation::Text { color, .. } => *color,
        _ => panic!("expected text"),
    };
    add_test_text(&mut state, annotation);
    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let painted: String = text_shapes(shapes)
        .into_iter()
        .filter(|text| text.override_text_color == Some(ink_color))
        .map(|text| text.galley.text().to_owned())
        .collect();
    assert_eq!(
        painted, "abcd",
        "a positioned 180-degree label must paint every glyph"
    );
}

#[test]
fn test_panned_rotated_label_paints_every_glyph() {
    let ctx = editor_context();
    let mut state = test_state(200, 200);
    state.pan = [-40.0, 25.0];
    let annotation = test_text([140.0, 60.0], "abcd", std::f32::consts::PI);
    let ink = match &annotation {
        Annotation::Text { color, .. } => *color,
        _ => panic!("expected text"),
    };
    add_test_text(&mut state, annotation);
    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let painted: String = text_shapes(shapes)
        .into_iter()
        .filter(|text| text.override_text_color == Some(ink_color))
        .map(|text| text.galley.text().to_owned())
        .collect();
    assert_eq!(
        painted, "abcd",
        "a panned rotated label inside the clip must paint every glyph"
    );
}

#[test]
fn test_combining_mark_overhang_survives_rotated_culling() {
    let ctx = editor_context();
    let mut state = test_state(200, 200);
    let content = "a\u{0301}";
    let annotation = test_text([140.0, 60.0], content, std::f32::consts::PI);
    let ink = match &annotation {
        Annotation::Text { color, .. } => *color,
        _ => panic!("expected text"),
    };
    add_test_text(&mut state, annotation);
    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let painted: String = text_shapes(shapes)
        .into_iter()
        .filter(|text| text.override_text_color == Some(ink_color))
        .map(|text| text.galley.text().to_owned())
        .collect();
    assert_eq!(
        painted, content,
        "a combining mark that overhangs its cell stays painted inside the clip"
    );
}

#[test]
fn test_text_preview_and_measure_agree_on_size() {
    let ink = swatch_ink("Black");
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let points_per_pixel = 0.5;

    for content in ["H", "a\tb", "a\u{2009}b", "a\u{2060}b", "a\u{4E2D}b"] {
        for font_size in [16.0_f32, 24.0, 48.0] {
            let ctx = egui::Context::default();
            configure_egui_fonts(&ctx);
            let transform = ViewportTransform::new(
                [0.0, 0.0],
                [900.0, 700.0],
                [200, 150],
                1.0,
                [0.0, 0.0],
                2.0,
            );
            let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    paint_text(
                        ui.painter(),
                        &transform,
                        [10.0, 10.0],
                        content,
                        ink,
                        font_size,
                        0.0,
                    );
                });
            });
            let inks: Vec<egui::epaint::TextShape> = text_shapes(shapes)
                .into_iter()
                .filter(|text| text.override_text_color == Some(ink_color))
                .collect();
            let layout = layout_text(content, font_size).expect("the bundled font loads");
            let drawable: Vec<_> = layout
                .glyphs
                .iter()
                .filter(|glyph| {
                    glyph
                        .display_char
                        .is_some_and(|character| !character.is_whitespace())
                })
                .collect();
            assert_eq!(
                inks.len(),
                drawable.len(),
                "{content:?} paints one ink shape per drawable glyph"
            );

            for (painted, glyph) in inks.iter().zip(drawable) {
                let pen = transform.image_to_screen([10.0 + glyph.x, 10.0])[0];
                let local = painted.galley.rows[0].glyphs[0].pos.x;
                assert!(
                    (painted.pos.x + local - pen).abs() <= 1.0,
                    "the {content:?} glyph at {} must sit at the core pen {pen}: {}",
                    glyph.char_index,
                    painted.pos.x
                );
            }

            let last = layout.glyphs.last().expect("the content has a placement");
            let right = transform.image_to_screen([10.0 + last.x + last.advance, 10.0])[0];
            let measured = 10.0 + layout.bounds.size[0];
            let measured = transform.image_to_screen([measured, 10.0])[0];
            assert!(
                (right - measured).abs() <= points_per_pixel,
                "the {content:?} pen at {font_size} px ends at {right}, measured {measured}"
            );
        }
    }
}

#[test]
fn test_forty_glyph_preview_matches_measurement_and_export_within_one_pixel() {
    let content = "A".repeat(40);
    let ink = swatch_ink("Black");
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let position = [20.0_f32, 20.0];

    for font_size in [16.0_f32, 24.0, 48.0] {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        ctx.set_pixels_per_point(1.0);
        let transform = ViewportTransform::new(
            [0.0, 0.0],
            [4000.0, 200.0],
            [4000, 200],
            1.0,
            [0.0, 0.0],
            1.0,
        );
        let layout = layout_text(&content, font_size).expect("the bundled font loads");
        let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_text(
                    ui.painter(),
                    &transform,
                    position,
                    &content,
                    ink,
                    font_size,
                    0.0,
                );
            });
        });
        let inks: Vec<egui::epaint::TextShape> = text_shapes(shapes)
            .into_iter()
            .filter(|text| text.override_text_color == Some(ink_color))
            .collect();
        assert_eq!(
            inks.len(),
            content.chars().count(),
            "every A at {font_size} px paints one ink shape"
        );

        for (index, shape) in inks.iter().enumerate() {
            let glyph = &layout.glyphs[index];
            let pen = transform.image_to_screen([position[0] + glyph.x, position[1]])[0];
            let local = shape.galley.rows[0].glyphs[0].pos.x;
            assert!(
                (shape.pos.x + local - pen).abs() <= 1.0,
                "the glyph {index} at {font_size} px starts at {}, the core pen is {pen}",
                shape.pos.x + local
            );
        }
        let last = layout.glyphs.last().expect("the label has placements");
        let last_pen =
            transform.image_to_screen([position[0] + last.x + last.advance, position[1]])[0];
        let box_pen =
            transform.image_to_screen([position[0] + layout.bounds.size[0], position[1]])[0];
        assert!(
            (last_pen - box_pen).abs() <= transform.points_per_pixel(),
            "the last pen plus its advance must end at the measured box width"
        );

        let mut doc =
            ImageDocument::new(RgbaImage::from_pixel(4000, 200, Rgba([255, 255, 255, 255])));
        doc.apply(EditCommand::AddAnnotation(Annotation::Text {
            position,
            content: content.clone(),
            color: ink,
            font_size,
            rotation_radians: 0.0,
        }))
        .expect("the text is added");
        let export = flatten_document(&doc).expect("flattening succeeds");

        let mut export_min = u32::MAX;
        let mut export_max = 0_u32;
        for (x, _y, pixel) in export.enumerate_pixels() {
            if pixel[0] < 250 || pixel[1] < 250 || pixel[2] < 250 {
                export_min = export_min.min(x);
                export_max = export_max.max(x);
            }
        }
        let mut preview_min = f32::INFINITY;
        let mut preview_max = f32::NEG_INFINITY;
        for shape in &inks {
            let uv = shape.galley.rows[0].glyphs[0].uv_rect;
            preview_min = preview_min.min(shape.pos.x + uv.offset.x);
            preview_max = preview_max.max(shape.pos.x + uv.offset.x + uv.size.x);
        }
        assert!(
            (preview_min - export_min as f32).abs() <= 1.0
                && (preview_max - (export_max as f32 + 1.0)).abs() <= 1.0,
            "the whole ink span at {font_size} px must agree: preview {preview_min}..{preview_max}, export {export_min}..{export_max}"
        );

        for (index, shape) in inks.iter().enumerate() {
            let glyph = &layout.glyphs[index];
            let pen = position[0] + glyph.x;
            let next = match layout.glyphs.get(index + 1) {
                Some(next) => position[0] + next.x,
                None => pen + glyph.advance,
            };
            let mut cell_min = u32::MAX;
            let mut cell_max = 0_u32;
            for x in pen.floor().max(0.0) as u32..next.ceil() as u32 {
                for y in 0..export.height() {
                    let pixel = export.get_pixel(x, y);
                    if pixel[0] < 250 || pixel[1] < 250 || pixel[2] < 250 {
                        cell_min = cell_min.min(x);
                        cell_max = cell_max.max(x);
                    }
                }
            }
            let uv = shape.galley.rows[0].glyphs[0].uv_rect;
            let preview_left = shape.pos.x + uv.offset.x;
            let preview_right = preview_left + uv.size.x;
            assert!(
                cell_min != u32::MAX,
                "the export has ink in the cell of glyph {index} at {font_size} px"
            );
            assert!(
                (preview_left - cell_min as f32).abs() <= 1.0
                    && (preview_right - (cell_max as f32 + 1.0)).abs() <= 1.0,
                "glyph {index} at {font_size} px: preview ink {preview_left}..{preview_right}, export ink {cell_min}..{cell_max}"
            );
        }
    }
}

/// Shapes painted by one direct `paint_arrow` call, with the transform the
/// call used.
fn paint_arrow_shapes(ink: [u8; 4]) -> (ViewportTransform, Vec<Shape>) {
    let ctx = egui::Context::default();
    let transform =
        ViewportTransform::new([0.0, 0.0], [900.0, 700.0], [120, 80], 1.0, [0.0, 0.0], 2.0);

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_arrow(
                ui.painter(),
                &transform,
                [10.0, 40.0],
                [110.0, 40.0],
                ink,
                6.0,
            );
        });
    });

    (transform, shapes)
}

fn arrow_points(transform: &ViewportTransform) -> [Pos2; 7] {
    compute_arrow_geometry([10.0, 40.0], [110.0, 40.0], 6.0)
        .expect("the tested arrow has geometry")
        .points
        .map(|point| Pos2::from(transform.image_to_screen(point)))
}

fn seven_vertex_meshes(shapes: &[Shape]) -> Vec<egui::Mesh> {
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Mesh(mesh) if mesh.vertices.len() == 7 => Some(mesh.as_ref().clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn test_paint_arrow_fills_and_outlines_the_shared_polygon() {
    let ink = swatch_ink("Red");
    let (transform, shapes) = paint_arrow_shapes(ink);
    let expected = arrow_points(&transform);
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
    let width = ARROW_OUTLINE_WIDTH * transform.points_per_pixel();

    let meshes = seven_vertex_meshes(&shapes);
    let mesh = meshes.last().expect("a seven-vertex mesh is painted");
    for (vertex, expected) in mesh.vertices.iter().zip(expected) {
        assert!(
            (vertex.pos - expected).length() < 1e-3,
            "vertex {:?} must sit on the shared polygon point {expected:?}",
            vertex.pos
        );
        assert_eq!(vertex.color, ink_color, "every vertex carries the ink");
    }
    let indices: Vec<u32> = ARROW_TRIANGLES.iter().flatten().copied().collect();
    assert_eq!(mesh.indices, indices, "the mesh uses the shared triangles");

    let segments: Vec<([Pos2; 2], Stroke)> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::LineSegment { points, stroke } => Some((*points, *stroke)),
            _ => None,
        })
        .collect();
    assert!(
        segments.len() >= 7,
        "the outline paints at least seven segments, found {}",
        segments.len()
    );
    for (index, (points, stroke)) in segments[segments.len() - 7..].iter().enumerate() {
        assert!(
            (points[0] - expected[index]).length() < 1e-3
                && (points[1] - expected[(index + 1) % 7]).length() < 1e-3,
            "segment {index} must join the polygon points in order"
        );
        assert_eq!(
            stroke.color, ink_color,
            "every outline segment uses the ink"
        );
        assert!(
            (stroke.width - width).abs() < 1e-3,
            "the outline must be {width} points wide, got {}",
            stroke.width
        );
    }

    let circles: Vec<egui::epaint::CircleShape> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Circle(circle) => Some(*circle),
            _ => None,
        })
        .collect();
    assert!(
        circles.len() >= 7,
        "the outline paints at least seven joins, found {}",
        circles.len()
    );
    for (circle, expected) in circles[circles.len() - 7..].iter().zip(expected) {
        assert!(
            (circle.center - expected).length() < 1e-3,
            "join {:?} must sit on the polygon point {expected:?}",
            circle.center
        );
        assert!(
            (circle.radius - width / 2.0).abs() < 1e-3,
            "a round join must have a radius of half the outline width"
        );
        assert_eq!(circle.fill, ink_color, "every join uses the ink");
    }
}

fn painted_color(shape: &Shape) -> Option<Color32> {
    match shape {
        Shape::Mesh(mesh) => mesh.vertices.first().map(|vertex| vertex.color),
        Shape::LineSegment { stroke, .. } => Some(stroke.color),
        Shape::Circle(circle) => Some(circle.fill),
        _ => None,
    }
}

fn arrow_stroke_width(shape: &Shape) -> Option<f32> {
    match shape {
        Shape::LineSegment { stroke, .. } => Some(stroke.width),
        _ => None,
    }
}

#[test]
fn test_paint_arrow_paints_the_contrast_edge_before_the_ink() {
    for (name, edge) in [
        ("Red", Color32::WHITE),
        ("Yellow", Color32::from_rgb(20, 22, 24)),
    ] {
        let ink = swatch_ink(name);
        let (transform, shapes) = paint_arrow_shapes(ink);
        let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
        let points_per_pixel = transform.points_per_pixel();
        let edge_width = arrow_edge_pass_width(6.0) * points_per_pixel;
        let ink_width = ARROW_OUTLINE_WIDTH * points_per_pixel;

        let kept: Vec<&Shape> = shapes
            .iter()
            .filter(|shape| match shape {
                Shape::Mesh(mesh) => mesh.vertices.len() == 7,
                Shape::LineSegment { .. } | Shape::Circle(_) => true,
                _ => false,
            })
            .collect();
        assert_eq!(
            kept.len(),
            30,
            "both passes paint a mesh, seven segments and seven joins"
        );

        for (index, shape) in kept.iter().enumerate() {
            let expected = if index < 15 { edge } else { ink_color };
            assert_eq!(
                painted_color(shape),
                Some(expected),
                "shape {index} of the {name} arrow must carry the {} color",
                if index < 15 { "edge" } else { "ink" }
            );
        }

        let meshes: Vec<&egui::Mesh> = kept
            .iter()
            .filter_map(|shape| match shape {
                Shape::Mesh(mesh) => Some(mesh.as_ref()),
                _ => None,
            })
            .collect();
        assert_eq!(meshes.len(), 2, "each pass fills the polygon once");
        let positions: Vec<Pos2> = meshes[0].vertices.iter().map(|vertex| vertex.pos).collect();
        let repeated: Vec<Pos2> = meshes[1].vertices.iter().map(|vertex| vertex.pos).collect();
        assert_eq!(positions, repeated, "both passes share the seven points");

        let widths: Vec<f32> = kept
            .iter()
            .filter_map(|shape| arrow_stroke_width(shape))
            .collect();
        assert_eq!(widths.len(), 14, "each pass strokes seven segments");
        for width in &widths[..7] {
            assert!(
                (width - edge_width).abs() < 1e-3,
                "the edge segments must be {edge_width} points wide, got {width}"
            );
        }
        for width in &widths[7..] {
            assert!(
                (width - ink_width).abs() < 1e-3,
                "the ink segments must be {ink_width} points wide, got {width}"
            );
        }
        assert!(
            widths[0] > widths[7],
            "the edge stroke must be wider than the ink stroke"
        );

        let radii: Vec<f32> = kept
            .iter()
            .filter_map(|shape| match shape {
                Shape::Circle(circle) => Some(circle.radius),
                _ => None,
            })
            .collect();
        assert_eq!(radii.len(), 14, "each pass joins seven corners");
        for radius in &radii[..7] {
            assert!(
                (radius - edge_width / 2.0).abs() < 1e-3,
                "an edge join must have a radius of half the edge stroke"
            );
        }
    }
}

/// Shapes painted by one direct `paint_highlight` call with `transform`, and
/// the feather width the call used.
fn paint_highlight_shapes_with_transform(
    transform: &ViewportTransform,
    points: &[[f32; 2]],
    stroke_width: f32,
    ink: [u8; 4],
) -> (f32, Vec<Shape>) {
    let ctx = egui::Context::default();
    let feather = highlight_feather(&ctx);

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_highlight(ui.painter(), transform, points, ink, stroke_width);
        });
    });

    (feather, shapes)
}

/// Shapes painted by one direct `paint_highlight` call, with the transform
/// and feather width the call used.
fn paint_highlight_shapes(
    points: &[[f32; 2]],
    stroke_width: f32,
    ink: [u8; 4],
) -> (ViewportTransform, f32, Vec<Shape>) {
    let transform =
        ViewportTransform::new([0.0, 0.0], [900.0, 700.0], [120, 80], 1.0, [0.0, 0.0], 1.0);
    let (feather, shapes) =
        paint_highlight_shapes_with_transform(&transform, points, stroke_width, ink);
    (transform, feather, shapes)
}

/// Screen transform at a 10% zoom on a 1x display.
fn zoomed_out_transform() -> ViewportTransform {
    ViewportTransform::new([0.0, 0.0], [900.0, 700.0], [120, 80], 0.1, [0.0, 0.0], 1.0)
}

/// Highlight path shapes carrying one ink color, body and caps alike.
fn highlight_paths(shapes: &[Shape], ink: Color32) -> Vec<egui::epaint::PathShape> {
    let ink_mode = egui::epaint::ColorMode::Solid(ink);
    shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Path(path) if path.fill == ink || path.stroke.color == ink_mode => {
                Some(path.clone())
            }
            _ => None,
        })
        .collect()
}

#[test]
fn test_highlight_cap_stays_on_the_radius_and_the_outward_half_plane() {
    let end = Pos2::new(40.0, 25.0);
    let toward = Pos2::new(90.0, 25.0);
    let radius = 8.0;

    let cap = highlight_cap(end, toward, radius);

    assert_eq!(
        cap.len(),
        HIGHLIGHT_CAP_ARC_STEPS + 1,
        "a cap holds one point per arc step plus both diameter ends"
    );
    let outward = (end - toward).normalized();
    for point in &cap {
        assert!(
            ((*point - end).length() - radius).abs() < 1e-4,
            "cap point {point:?} must sit on the {radius} radius"
        );
        assert!(
            (*point - end).dot(outward) >= -1e-4,
            "cap point {point:?} must not cross onto the body side of the end line"
        );
    }

    let apex = cap[HIGHLIGHT_CAP_ARC_STEPS / 2];
    let expected_apex = end + outward * radius;
    assert!(
        (apex - expected_apex).length() < 1e-4,
        "the apex {apex:?} must sit {radius} beyond the end at {expected_apex:?}"
    );

    let signed_area: f32 = cap
        .iter()
        .zip(cap.iter().cycle().skip(1))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum();
    assert!(
        signed_area > 0.0,
        "the cap points must run clockwise, epaint's preferred fill winding"
    );
}

#[test]
fn test_highlight_feather_follows_tessellation_options_and_pixels_per_point() {
    let ctx = egui::Context::default();
    ctx.set_pixels_per_point(2.0);
    ctx.tessellation_options_mut(|options| {
        options.feathering = true;
        options.feathering_size_in_pixels = 2.0;
    });
    crate::test_support::run_frame(&ctx, Vec::new(), |_| {});

    assert!(
        (highlight_feather(&ctx) - 1.0).abs() < 1e-6,
        "two feather pixels at two pixels per point is one logical point"
    );

    ctx.tessellation_options_mut(|options| options.feathering = false);
    assert_eq!(
        highlight_feather(&ctx),
        0.0,
        "feathering off must report no feather"
    );
}

#[test]
fn test_highlight_body_ends_pull_back_by_half_the_feather() {
    let points = vec![
        Pos2::new(0.0, 0.0),
        Pos2::new(100.0, 0.0),
        Pos2::new(100.0, 100.0),
    ];
    let feather = 2.0;

    let mut body = points.clone();
    pull_back_highlight_ends(&mut body, feather);

    assert!(
        (body[0] - Pos2::new(1.0, 0.0)).length() < 1e-4,
        "the start moves one half-feather along the first segment, got {:?}",
        body[0]
    );
    assert!(
        (body[2] - Pos2::new(100.0, 99.0)).length() < 1e-4,
        "the end moves one half-feather back along the last segment, got {:?}",
        body[2]
    );
    assert_eq!(body[1], points[1], "interior points stay put");
}

#[test]
fn test_highlight_body_pull_back_keeps_a_short_segment_body() {
    let points = vec![Pos2::new(0.0, 0.0), Pos2::new(0.1, 0.0)];
    let feather = 10.0;

    let mut body = points.clone();
    pull_back_highlight_ends(&mut body, feather);

    assert!(
        (body[0] - Pos2::new(0.025, 0.0)).length() < 1e-5,
        "the start stops at a quarter of the short segment, got {:?}",
        body[0]
    );
    assert!(
        (body[1] - Pos2::new(0.075, 0.0)).length() < 1e-5,
        "the end stops at a quarter of the short segment, got {:?}",
        body[1]
    );
    assert!(
        body[1].x > body[0].x,
        "the body must keep covering the short segment: {:?} then {:?}",
        body[0],
        body[1]
    );
}

#[test]
fn test_highlight_body_pull_back_is_a_no_op_without_feathering() {
    let points = vec![Pos2::new(1.0, 2.0), Pos2::new(3.0, 4.0)];

    let mut body = points.clone();
    pull_back_highlight_ends(&mut body, 0.0);

    assert_eq!(
        body, points,
        "a feather of zero must leave the body untouched"
    );
}

#[test]
fn test_paint_highlight_round_caps_reach_both_ends() {
    let (ink, stroke_color) = highlight_ink();
    let points = [[10.0, 40.0], [60.0, 30.0], [110.0, 40.0]];
    let stroke_width = 10.0;

    let (transform, feather, shapes) = paint_highlight_shapes(&points, stroke_width, ink);
    let paths = highlight_paths(&shapes, stroke_color);

    assert_eq!(
        paths.len(),
        3,
        "a multi-point highlight paints the body and two caps"
    );
    let width = stroke_width * transform.points_per_pixel();
    let radius = width / 2.0;
    let screen_points: Vec<Pos2> = points
        .iter()
        .map(|point| Pos2::from(transform.image_to_screen(*point)))
        .collect();
    let body = paths
        .iter()
        .find(|path| !path.closed)
        .expect("the body is an open path");
    let mut expected_body = screen_points.clone();
    pull_back_highlight_ends(&mut expected_body, feather);
    assert_eq!(
        body.points, expected_body,
        "the body line starts and ends inside the true ends by half a feather"
    );

    let mut caps = paths.iter().filter(|path| path.closed);
    let start_cap = caps.next().expect("the start cap is painted");
    let end_cap = caps.next().expect("the end cap is painted");
    assert!(caps.next().is_none(), "no more than two caps are painted");

    for (cap, end, toward) in [
        (start_cap, screen_points[0], screen_points[1]),
        (
            end_cap,
            screen_points[screen_points.len() - 1],
            screen_points[screen_points.len() - 2],
        ),
    ] {
        let last = cap.points.len() - 1;
        let diameter_mid = Pos2::new(
            (cap.points[0].x + cap.points[last].x) / 2.0,
            (cap.points[0].y + cap.points[last].y) / 2.0,
        );
        assert!(
            (diameter_mid - end).length() < 1e-4,
            "the cap diameter must stay on the true end {end:?}, got {diameter_mid:?}"
        );

        let outward = (end - toward).normalized();
        let reach = cap
            .points
            .iter()
            .map(|point| (*point - end).dot(outward))
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (reach - radius).abs() < 1e-4,
            "the cap at {end:?} must reach {radius} past the end, got {reach}"
        );
    }
}

#[test]
fn test_paint_highlight_skips_caps_below_two_feathers() {
    let (ink, stroke_color) = highlight_ink();
    let points = [[10.0, 40.0], [110.0, 40.0]];
    let transform = zoomed_out_transform();

    let (feather, shapes) = paint_highlight_shapes_with_transform(&transform, &points, 24.0, ink);
    let width = 24.0 * transform.points_per_pixel();
    let radius = width / 2.0;
    assert!(
        feather <= radius && radius < 2.0 * feather,
        "the tested cap sits between one and two feathers: radius {radius}, feather {feather}"
    );

    let paths = highlight_paths(&shapes, stroke_color);
    assert_eq!(
        paths.len(),
        1,
        "a cap below two feathers paints a plain line without caps"
    );
    assert!(!paths[0].closed, "the only path is the body line");
    assert_eq!(
        paths[0].points,
        points
            .map(|point| Pos2::from(transform.image_to_screen(point)))
            .to_vec(),
        "a thin highlight must not pull its body back"
    );
}

#[test]
fn test_paint_highlight_draws_one_disc_for_a_stroke_shorter_than_the_feather() {
    let (ink, stroke_color) = highlight_ink();
    let points = [[40.0, 40.0], [44.0, 40.0]];
    let transform = zoomed_out_transform();

    let (feather, shapes) = paint_highlight_shapes_with_transform(&transform, &points, 64.0, ink);
    let width = 64.0 * transform.points_per_pixel();
    let radius = width / 2.0;
    let screen: Vec<Pos2> = points
        .iter()
        .map(|point| Pos2::from(transform.image_to_screen(*point)))
        .collect();
    assert!(
        (screen[1] - screen[0]).length() < feather,
        "the tested stroke is shorter than the feather"
    );

    assert!(
        highlight_paths(&shapes, stroke_color).is_empty(),
        "a stroke shorter than the feather paints no body or caps"
    );
    let circles: Vec<egui::epaint::CircleShape> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Circle(circle) if circle.fill == stroke_color => Some(*circle),
            _ => None,
        })
        .collect();
    assert_eq!(circles.len(), 1, "the stroke collapses to one disc");
    let middle = screen[0] + (screen[1] - screen[0]) * 0.5;
    assert!(
        (circles[0].center - middle).length() < 1e-4,
        "the disc sits at the midpoint of the ends"
    );
    assert!(
        (circles[0].radius - radius).abs() < 1e-4,
        "the disc has half the stroke width as its radius"
    );
}

/// Assert intersecting caps were clipped to their own half-disc and side of
/// the bisector between the cap centres.
fn assert_caps_split_at_bisector(
    transform: &ViewportTransform,
    points: &[[f32; 2]],
    stroke_width: f32,
    shapes: &[Shape],
    ink: Color32,
) {
    let paths = highlight_paths(shapes, ink);
    let pieces: Vec<&egui::epaint::PathShape> = paths.iter().filter(|path| path.closed).collect();
    assert_eq!(
        pieces.len(),
        2,
        "intersecting caps paint two clipped pieces"
    );

    let screen: Vec<Pos2> = points
        .iter()
        .map(|point| Pos2::from(transform.image_to_screen(*point)))
        .collect();
    let start = screen[0];
    let end = screen[screen.len() - 1];
    let start_outward = (start - screen[1]).normalized();
    let end_outward = (end - screen[screen.len() - 2]).normalized();
    let normal = (end - start).normalized();
    let middle = start + (end - start) * 0.5;
    let radius = stroke_width * transform.points_per_pixel() / 2.0;

    for (piece, center, outward, side) in [
        (pieces[0], start, start_outward, -1.0),
        (pieces[1], end, end_outward, 1.0),
    ] {
        for point in &piece.points {
            assert!(
                (*point - center).length() <= radius + 1e-3,
                "cap vertex {point:?} must stay inside its {radius} half-disc"
            );
            assert!(
                (*point - center).dot(outward) >= -1e-3,
                "cap vertex {point:?} must stay on the cap's outward side"
            );
            assert!(
                side * (*point - middle).dot(normal) >= -1e-3,
                "cap vertex {point:?} must stay on its own side of the bisector"
            );
        }
    }
}

#[test]
fn test_paint_highlight_splits_intersecting_caps_for_a_u_shape() {
    let (ink, stroke_color) = highlight_ink();
    let points = [[20.0, 20.0], [20.0, 60.0], [38.0, 60.0], [38.0, 20.0]];

    let (transform, _, shapes) = paint_highlight_shapes(&points, 20.0, ink);

    assert_caps_split_at_bisector(&transform, &points, 20.0, &shapes, stroke_color);
}

#[test]
fn test_paint_highlight_splits_intersecting_caps_for_a_loop() {
    let (ink, stroke_color) = highlight_ink();
    let points = [
        [200.0, 200.0],
        [300.0, 200.0],
        [300.0, 300.0],
        [100.0, 300.0],
        [100.0, 200.0],
        [176.0, 200.0],
    ];

    let (transform, _, shapes) = paint_highlight_shapes(&points, 24.0, ink);

    assert_caps_split_at_bisector(&transform, &points, 24.0, &shapes, stroke_color);
}

#[test]
fn test_paint_highlight_keeps_two_caps_facing_away() {
    let (ink, stroke_color) = highlight_ink();
    let points = [[50.0, 20.0], [54.0, 20.0]];

    let (_, _, shapes) = paint_highlight_shapes(&points, 12.0, ink);
    let paths = highlight_paths(&shapes, stroke_color);

    assert_eq!(
        paths.len(),
        3,
        "a short straight stroke keeps its body and two caps"
    );
    let caps: Vec<&egui::epaint::PathShape> = paths.iter().filter(|path| path.closed).collect();
    assert_eq!(
        caps.len(),
        2,
        "caps facing away from each other must stay two separate caps"
    );
    for cap in caps {
        assert_eq!(
            cap.points.len(),
            HIGHLIGHT_CAP_ARC_STEPS + 1,
            "a cap that does not intersect stays a full half-disc"
        );
    }
}

#[test]
fn test_paint_highlight_dedupes_a_shift_drag_that_returns_to_its_anchor() {
    let (ink, stroke_color) = highlight_ink();
    // A Shift highlight drag truncates its points to the anchor and pushes the
    // snapped point, so returning to the anchor leaves [anchor, anchor].
    let anchor = [20.0, 20.0];

    let (_, _, shapes) = paint_highlight_shapes(&[anchor, anchor], 10.0, ink);

    assert!(
        highlight_paths(&shapes, stroke_color).is_empty(),
        "repeated screen points must not paint a body or caps"
    );
    let circles: Vec<egui::epaint::CircleShape> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Circle(circle) if circle.fill == stroke_color => Some(*circle),
            _ => None,
        })
        .collect();
    assert_eq!(
        circles.len(),
        1,
        "a stroke that collapses to one screen point paints one dot"
    );
}

/// Highlight paths painted by one editor frame.
fn editor_highlight_paths(state: &mut EditorState, ink: Color32) -> Vec<egui::epaint::PathShape> {
    let ctx = editor_context();
    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, state);
    });
    highlight_paths(&shapes, ink)
}

#[test]
fn test_committed_and_draft_highlights_paint_the_same_shapes() {
    let (ink, stroke_color) = highlight_ink();
    let points = vec![[20.0, 20.0], [80.0, 40.0], [120.0, 90.0]];
    let stroke_width = 10.0;

    let mut committed = test_state(200, 150);
    committed
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Highlight {
            points: points.clone(),
            color: ink,
            stroke_width,
        }))
        .expect("the committed highlight is added");

    let mut draft = test_state(200, 150);
    draft.active_color = ink;
    draft.highlight_width = stroke_width;
    draft.active_draft = Some(ActiveDraft::Highlight(HighlightDraft { points }));

    let committed_paths = editor_highlight_paths(&mut committed, stroke_color);
    let draft_paths = editor_highlight_paths(&mut draft, stroke_color);

    assert_eq!(
        committed_paths.len(),
        3,
        "the committed highlight paints the body and two caps"
    );
    assert_eq!(
        committed_paths, draft_paths,
        "a draft highlight must paint exactly the committed highlight's shapes"
    );
}

#[test]
fn test_rotated_preview_uses_export_pivot_for_ink_and_edge() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    let transform =
        ViewportTransform::new([0.0, 0.0], [900.0, 700.0], [120, 80], 1.0, [0.0, 0.0], 2.0);
    let position = [10.0, 10.0];
    let rotation_radians = std::f32::consts::FRAC_PI_2;
    let layout = layout_text("Hello", 24.0).expect("the bundled font loads");
    let pivot = layout.bounds.pivot_at(position);
    let ink = swatch_ink("Black");
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_text(
                ui.painter(),
                &transform,
                position,
                "Hello",
                ink,
                24.0,
                rotation_radians,
            );
        });
    });
    let texts: Vec<egui::epaint::TextShape> = shapes
        .into_iter()
        .filter_map(|shape| match shape {
            Shape::Text(text) => Some(text),
            _ => None,
        })
        .collect();
    let ink_shapes: Vec<&egui::epaint::TextShape> = texts
        .iter()
        .filter(|text| text.override_text_color == Some(ink_color))
        .collect();
    assert_eq!(
        ink_shapes.len(),
        5,
        "the ink copy is painted for every glyph"
    );
    let points_per_pixel = transform.points_per_pixel();
    let drawable: Vec<_> = layout
        .glyphs
        .iter()
        .filter(|glyph| glyph.display_char.is_some())
        .collect();

    for (shape, glyph) in ink_shapes.iter().zip(drawable) {
        assert!(
            (shape.angle - rotation_radians).abs() < 1e-6,
            "the ink shape carries the label angle"
        );
        let local = shape.galley.rows[0].glyphs[0].pos;
        let unrotated = rotate_about(
            transform.screen_to_image([shape.pos.x, shape.pos.y]),
            pivot,
            -rotation_radians,
        );
        let baseline = [
            unrotated[0] + local.x / points_per_pixel,
            unrotated[1] + local.y / points_per_pixel,
        ];
        let expected = [
            position[0] + glyph.x,
            position[1] + layout.baseline(glyph.line),
        ];
        assert!(
            (baseline[0] - expected[0]).abs() < 1e-3 && (baseline[1] - expected[1]).abs() < 1e-3,
            "the glyph baseline {baseline:?} sits at the rotated core point {expected:?}"
        );
    }

    let reach = text_edge_reach(24.0) * points_per_pixel;
    let ink_origins: Vec<Pos2> = ink_shapes.iter().map(|shape| shape.pos).collect();
    for edge in texts
        .iter()
        .filter(|text| text.override_text_color != Some(ink_color))
    {
        assert!(
            (edge.angle - rotation_radians).abs() < 1e-6,
            "every edge copy shares the label angle"
        );
        let nearest = ink_origins
            .iter()
            .map(|origin| (edge.pos - *origin).length())
            .fold(f32::INFINITY, f32::min);
        assert!(
            (nearest - reach).abs() < 1e-3,
            "every edge copy keeps the export reach from a glyph origin"
        );
    }
}

#[test]
fn test_rotated_selection_outline_and_handle_follow_zoom() {
    for zoom in [1.0_f32, 2.0] {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        crate::icons::install(&ctx).expect("the embedded icon masks install");
        let mut state = test_state(200, 150);
        let annotation = test_text([40.0, 50.0], "label", 0.5);
        let text_box = measure_text_box("label", 24.0).expect("the bundled font loads");
        let centre = text_centre(&annotation);
        add_test_text(&mut state, annotation.clone());
        state.selection = Some(SelectedItem::Annotation(0));
        state.set_zoom(zoom);
        let transform = settled_canvas_transform(&ctx, &mut state);
        let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
        let mut flattened = Vec::new();
        flatten_shapes(&shapes, &mut flattened);

        let expected_corners: Vec<Pos2> = [
            [0.0, 0.0],
            [text_box.size[0], 0.0],
            [text_box.size[0], text_box.size[1]],
            [0.0, text_box.size[1]],
        ]
        .iter()
        .map(|corner| {
            let point = [
                annotation_position(&annotation)[0] + corner[0],
                annotation_position(&annotation)[1] + corner[1],
            ];
            Pos2::from(transform.image_to_screen(rotate_about(point, centre, 0.5)))
        })
        .collect();

        let halo = overlay_color(SELECTION_HALO);
        let mut endpoints = Vec::new();
        for shape in &flattened {
            if let Shape::LineSegment { points, stroke } = shape
                && stroke.color == halo
            {
                endpoints.extend_from_slice(points);
            }
        }
        assert_eq!(
            endpoints.len(),
            2 * expected_corners.len(),
            "zoom {zoom} draws the closed text outline"
        );
        for expected in &expected_corners {
            assert!(
                endpoints
                    .iter()
                    .any(|endpoint| (*endpoint - *expected).length() < 1e-3),
                "zoom {zoom} keeps a corner at {expected:?}"
            );
        }

        let handle = EditorState::text_rotation_handle(&annotation, transform.points_per_pixel())
            .expect("the text label exposes a rotation handle");
        let handle_screen = Pos2::from(transform.image_to_screen(handle));
        let fill = overlay_color(SELECTION_HANDLE_FILL);
        let circles: Vec<egui::epaint::CircleShape> = flattened
            .iter()
            .filter_map(|shape| match shape {
                Shape::Circle(circle)
                    if (circle.radius - SELECTION_HANDLE_RADIUS).abs() < 1e-6
                        && circle.fill == fill =>
                {
                    Some(*circle)
                }
                _ => None,
            })
            .collect();
        assert_eq!(circles.len(), 1, "zoom {zoom} paints one rotation handle");
        assert!(
            (circles[0].center - handle_screen).length() < 1e-3,
            "zoom {zoom} keeps the handle at the shared position"
        );

        let top_centre = [
            annotation_position(&annotation)[0] + text_box.size[0] / 2.0,
            annotation_position(&annotation)[1],
        ];
        let top_centre_screen =
            Pos2::from(transform.image_to_screen(rotate_about(top_centre, centre, 0.5)));
        assert!(
            ((circles[0].center - top_centre_screen).length() - TEXT_ROTATION_HANDLE_OFFSET_POINTS)
                .abs()
                < 1e-3,
            "zoom {zoom} keeps the handle a constant screen offset above the label"
        );
    }
}

#[test]
fn test_selection_handles_keep_screen_size_at_different_zooms() {
    for zoom in [1.0_f32, 2.0] {
        let ctx = editor_context();
        let mut state = test_state(200, 150);
        add_test_arrow(
            &mut state,
            test_arrow([20.0, 40.0], [120.0, 40.0], swatch_ink("Red"), 4.0),
        );
        state.selection = Some(SelectedItem::Annotation(0));
        state.set_zoom(zoom);
        run_frame(&ctx, &mut state, Vec::new());
        let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
        let transform = ViewportTransform::new(
            [canvas.min.x, canvas.min.y],
            [canvas.width(), canvas.height()],
            [state.document.width(), state.document.height()],
            state.zoom,
            state.pan,
            2.0,
        );

        let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
            let _ = draw_editor_frame(ctx, &mut state);
        });
        let mut flattened = Vec::new();
        flatten_shapes(&shapes, &mut flattened);
        let fill = overlay_color(SELECTION_HANDLE_FILL);
        let handles: Vec<egui::epaint::CircleShape> = flattened
            .iter()
            .filter_map(|shape| match shape {
                Shape::Circle(circle)
                    if (circle.radius - SELECTION_HANDLE_RADIUS).abs() < 1e-6
                        && circle.fill == fill =>
                {
                    Some(*circle)
                }
                _ => None,
            })
            .collect();
        assert_eq!(handles.len(), 2, "zoom {zoom} paints two endpoint handles");
        for point in [[20.0, 40.0], [120.0, 40.0]] {
            let expected = Pos2::from(transform.image_to_screen(point));
            assert!(
                handles
                    .iter()
                    .any(|handle| (handle.center - expected).length() < 1e-3),
                "zoom {zoom} must keep a handle at {expected:?}"
            );
        }
    }
}

#[test]
fn test_paint_text_lays_out_lines_at_the_shared_line_height() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    let transform =
        ViewportTransform::new([0.0, 0.0], [900.0, 700.0], [120, 80], 1.0, [0.0, 0.0], 2.0);
    let ink = swatch_ink("Black");
    let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint_text(
                ui.painter(),
                &transform,
                [10.0, 10.0],
                "AA\nBB",
                ink,
                24.0,
                0.0,
            );
        });
    });
    let lines: Vec<_> = text_shapes(shapes)
        .into_iter()
        .filter(|text| text.override_text_color == Some(ink_color))
        .collect();

    assert_eq!(lines.len(), 4, "every glyph paints its own ink shape");
    let step = text_line_height(24.0) * transform.points_per_pixel();
    let first_row = lines[0].pos.y;
    let second_row = lines[2].pos.y;
    let distance = second_row - first_row;
    assert!(
        (lines[1].pos.y - first_row).abs() < 1e-3,
        "the two glyphs of the first row share a baseline"
    );
    assert!(
        (distance - step).abs() < 1e-3,
        "the rows sit {distance} points apart, expected {step}"
    );
}

#[test]
fn test_text_preview_matches_export_ink_extent() {
    for font_size in [24.0_f32, 48.0] {
        let ctx = egui::Context::default();
        configure_egui_fonts(&ctx);
        ctx.set_pixels_per_point(1.0);
        let transform =
            ViewportTransform::new([0.0, 0.0], [900.0, 700.0], [200, 200], 1.0, [0.0, 0.0], 1.0);
        let ink = swatch_ink("Black");
        let ink_color = Color32::from_rgba_unmultiplied(ink[0], ink[1], ink[2], ink[3]);
        let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                paint_text(
                    ui.painter(),
                    &transform,
                    [20.0, 20.0],
                    "H",
                    ink,
                    font_size,
                    0.0,
                );
            });
        });
        let text = text_shapes(shapes)
            .into_iter()
            .find(|text| text.override_text_color == Some(ink_color))
            .expect("the ink galley is painted");
        let glyph = text.galley.rows[0]
            .glyphs
            .iter()
            .find(|glyph| glyph.chr == 'H')
            .expect("the H glyph is laid out");

        let mut doc =
            ImageDocument::new(RgbaImage::from_pixel(200, 200, Rgba([255, 255, 255, 255])));
        doc.apply(EditCommand::AddAnnotation(Annotation::Text {
            position: [20.0, 20.0],
            content: "H".to_string(),
            color: ink,
            font_size,
            rotation_radians: 0.0,
        }))
        .expect("the text is added");
        let flattened = minisnap_core::render::flatten_document(&doc).expect("flattening succeeds");
        let mut min = [u32::MAX; 2];
        let mut max = [0_u32; 2];
        for (x, y, pixel) in flattened.enumerate_pixels() {
            if pixel[0] < 255 || pixel[1] < 255 || pixel[2] < 255 {
                min[0] = min[0].min(x);
                min[1] = min[1].min(y);
                max[0] = max[0].max(x);
                max[1] = max[1].max(y);
            }
        }
        let export = [(max[0] - min[0] + 1) as f32, (max[1] - min[1] + 1) as f32];
        let preview = [glyph.uv_rect.size.x, glyph.uv_rect.size.y];
        assert!(
            (preview[0] - export[0]).abs() <= 1.0 && (preview[1] - export[1]).abs() <= 1.0,
            "at {font_size} px the preview glyph {preview:?} must match the export ink {export:?}"
        );
    }
}

#[test]
fn test_rectangle_preview_uses_the_shared_corners() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let rect = AnnotationRect::from_corners([20.0, 20.0], [120.0, 90.0])
        .expect("the test corners are finite");
    assert!(state.commit_annotation(Annotation::Rectangle {
        rect,
        color: [229, 57, 53, 255],
        stroke_width: 4.0,
        filled: false,
    }));
    run_frame(&ctx, &mut state, Vec::new());

    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let transform = ViewportTransform::new(
        [canvas.min.x, canvas.min.y],
        [canvas.width(), canvas.height()],
        [state.document.width(), state.document.height()],
        state.zoom,
        state.pan,
        2.0,
    );
    let expected: Vec<Pos2> = rect
        .corners()
        .iter()
        .map(|point| Pos2::from(transform.image_to_screen(*point)))
        .collect();
    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let circles: Vec<Pos2> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Circle(circle) => Some(circle.center),
            _ => None,
        })
        .collect();
    for expected in &expected {
        assert!(
            circles
                .iter()
                .any(|painted| (*painted - *expected).length() < 0.01),
            "the round-corner preview must paint a vertex disc at {expected:?}"
        );
    }
}

#[test]
fn test_ellipse_preview_uses_the_shared_contour() {
    let ctx = editor_context();
    let mut state = test_state(200, 150);
    let rect = AnnotationRect::from_corners([20.0, 20.0], [120.0, 90.0])
        .expect("the test corners are finite");
    assert!(state.commit_annotation(Annotation::Ellipse {
        rect,
        color: [30, 136, 229, 255],
        stroke_width: 4.0,
        filled: false,
    }));
    run_frame(&ctx, &mut state, Vec::new());

    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let transform = ViewportTransform::new(
        [canvas.min.x, canvas.min.y],
        [canvas.width(), canvas.height()],
        [state.document.width(), state.document.height()],
        state.zoom,
        state.pan,
        2.0,
    );
    let contour = ellipse_contour(rect.centre(), [rect.width() * 0.5, rect.height() * 0.5]);
    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let circles: Vec<Pos2> = shapes
        .iter()
        .filter_map(|shape| match shape {
            Shape::Circle(circle) => Some(circle.center),
            _ => None,
        })
        .collect();
    for point in &contour {
        let expected = Pos2::from(transform.image_to_screen(*point));
        assert!(
            circles
                .iter()
                .any(|painted| (*painted - expected).length() < 0.01),
            "the round-join preview must paint a vertex disc at {expected:?}"
        );
    }
}

#[test]
fn test_callout_preview_paints_the_shared_text_and_arrow() {
    let ctx = editor_context();
    let mut state = test_state(240, 180);
    let anchor = [100.0, 100.0];
    let head = [200.0, 30.0];
    assert!(state.commit_annotation(Annotation::Callout {
        anchor,
        head,
        content: "note".to_string(),
        color: [229, 57, 53, 255],
        font_size: 24.0,
    }));
    run_frame(&ctx, &mut state, Vec::new());

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let text = crate::test_support::find_text_shape(&shapes, |text| {
        text.galley.text() == "n"
            && text.galley.job.sections.iter().any(|section| {
                matches!(
                    &section.format.font_id.family,
                    egui::FontFamily::Name(name) if name.as_ref() == "annotation"
                )
            })
    })
    .expect("the callout preview paints its text in the annotation face");
    assert!(
        text.galley.rows.iter().any(|row| !row.glyphs.is_empty()),
        "the callout text has glyphs"
    );

    let geometry = callout_geometry(anchor, head, "note", 24.0).expect("the callout lays out");
    let arrow = geometry.arrow.expect("the callout has an arrow");
    let mesh = shapes
        .iter()
        .find_map(|shape| match shape {
            Shape::Mesh(mesh) if mesh.vertices.len() == 7 => Some(mesh),
            _ => None,
        })
        .expect("the callout preview paints the shared arrow polygon");
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let transform = ViewportTransform::new(
        [canvas.min.x, canvas.min.y],
        [canvas.width(), canvas.height()],
        [state.document.width(), state.document.height()],
        state.zoom,
        state.pan,
        2.0,
    );
    for (vertex, point) in mesh.vertices.iter().zip(arrow.points) {
        let expected = Pos2::from(transform.image_to_screen(point));
        assert!(
            (vertex.pos - expected).length() < 0.01,
            "the preview arrow must use the shared polygon"
        );
    }
}
