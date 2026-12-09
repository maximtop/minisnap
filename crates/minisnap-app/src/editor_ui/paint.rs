use std::sync::Arc;

use egui::{Color32, Pos2, Rect, Shape, Stroke, Vec2};
use minisnap_core::document::{Annotation, AnnotationRect};
use minisnap_core::render::{
    ARROW_OUTLINE_WIDTH, ARROW_TRIANGLES, HIGHLIGHT_ALPHA, TextLayout, arrow_edge_pass_width,
    callout_geometry, callout_geometry_with_layout, callout_stroke_width, compute_arrow_geometry,
    contrast_edge, egui_text_size, ellipse_contour, ink_stroke_width, layout_text,
    measure_text_box, rotate_about, text_edge_reach,
};

use crate::editor_state::{ActiveDraft, EditorState, ToolKind, ViewportTransform};

use super::fonts::annotation_font;
use super::text_edit::{paint_inline_cursor, paint_inline_hint};

/// Consecutive highlight points closer than this distance in logical points
/// merge; a point at exactly this distance is kept.
const HIGHLIGHT_SCREEN_EPSILON: f32 = 0.01;

/// Segments of a highlight end cap's semicircle.
const HIGHLIGHT_CAP_ARC_STEPS: usize = 16;

/// Copies of a text label placed on a ring to fake the export text edge.
const TEXT_EDGE_RING_STEPS: usize = 16;

/// Screen radius of a selected annotation's handle.
const SELECTION_HANDLE_RADIUS: f32 = 5.0;

/// Screen width of the frame around the selected image layer.
const SELECTION_LAYER_FRAME_WIDTH: f32 = 1.5;

/// Screen side of a selected layer's corner handle.
const SELECTION_LAYER_HANDLE_SIZE: f32 = 9.0;

/// Corner radius of a selected layer's corner handle.
const SELECTION_LAYER_HANDLE_RADIUS: f32 = 2.0;

/// Width of the outline around a selected annotation's handle.
const SELECTION_HANDLE_OUTLINE_WIDTH: f32 = 1.5;

/// Screen width the selection halo adds outside the arrow's drawn edge.
const SELECTION_HALO_PADDING: f32 = 3.0;

/// Halo drawn under a selected annotation.
const SELECTION_HALO: [u8; 4] = [30, 136, 229, 235];

/// Fill of a selected annotation's handle.
const SELECTION_HANDLE_FILL: [u8; 4] = [255, 255, 255, 255];

/// Outline of a selected annotation's handle.
const SELECTION_HANDLE_OUTLINE: [u8; 4] = [30, 136, 229, 255];

/// Convert an RGBA overlay color to the painter's premultiplied color.
pub(super) fn overlay_color(rgba: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(rgba[0], rgba[1], rgba[2], rgba[3])
}

/// Whether the active move, resize, or strength edit previews effect `index`.
pub(super) fn is_live_effect_drag(state: &EditorState, index: usize) -> bool {
    match &state.active_draft {
        Some(ActiveDraft::AnnotationDrag {
            index: draft_index,
            original,
            travelled: true,
            ..
        })
        | Some(ActiveDraft::SizeEdit {
            index: draft_index,
            original,
            ..
        }) => *draft_index == index && original.is_pixel_effect(),
        _ => false,
    }
}

/// Paint a rectangle or ellipse from the contour the export uses.
pub(super) fn paint_box_shape(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    rect: AnnotationRect,
    color: [u8; 4],
    stroke_width: f32,
    filled: bool,
    ellipse: bool,
) {
    if rect.is_empty() {
        return;
    }
    let image_points: Vec<[f32; 2]> = if ellipse {
        ellipse_contour(rect.centre(), [rect.width() * 0.5, rect.height() * 0.5])
    } else {
        rect.corners().to_vec()
    };
    let points: Vec<Pos2> = image_points
        .iter()
        .map(|point| Pos2::from(transform.image_to_screen(*point)))
        .collect();
    let ink = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
    let width = ink_stroke_width(stroke_width) * transform.points_per_pixel();
    if filled {
        painter.add(Shape::convex_polygon(points.clone(), ink, Stroke::NONE));
    }
    paint_round_stroke(painter, &points, Stroke::new(width, ink));
}

/// Stroke a closed contour with the round joins export uses.
///
/// epaint draws closed lines with miter corners, and its miter tip sticks out
/// past the round corner of an exported stroke. A disc at every vertex carries
/// the round join.
fn paint_round_stroke(painter: &egui::Painter, points: &[Pos2], stroke: Stroke) {
    for index in 0..points.len() {
        painter.line_segment([points[index], points[(index + 1) % points.len()]], stroke);
    }
    for point in points {
        painter.circle_filled(*point, stroke.width / 2.0, stroke.color);
    }
}

/// Paint the in-flight outline of a blur or spotlight rectangle.
pub(super) fn paint_effect_outline(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    rect: AnnotationRect,
) {
    let corners = rect
        .corners()
        .map(|point| Pos2::from(transform.image_to_screen(point)));
    painter.add(Shape::closed_line(
        corners.to_vec(),
        Stroke::new(SELECTION_HALO_PADDING, overlay_color(SELECTION_HALO)),
    ));
}

/// Paint a text-with-arrow from the geometry the export uses.
pub(super) fn paint_callout(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    anchor: [f32; 2],
    head: [f32; 2],
    content: &str,
    color: [u8; 4],
    font_size: f32,
) {
    let Some(geometry) = callout_geometry(anchor, head, content, font_size) else {
        return;
    };
    if let Some(arrow) = geometry.arrow.as_ref() {
        paint_arrow_geometry(
            painter,
            transform,
            arrow,
            color,
            callout_stroke_width(font_size),
        );
    }
    paint_text_layout(
        painter,
        transform,
        geometry.position,
        &geometry.layout,
        color,
        0.0,
    );
}

/// Paint the outline just outside a selected annotation's drawn edge.
pub(super) fn paint_selection_halo(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    annotation: &Annotation,
) {
    let color = overlay_color(SELECTION_HALO);
    match annotation {
        Annotation::Arrow {
            start,
            end,
            stroke_width,
            ..
        } => {
            let Some(geometry) = compute_arrow_geometry(*start, *end, *stroke_width) else {
                return;
            };
            let points = geometry
                .points
                .map(|point| Pos2::from(transform.image_to_screen(point)));
            let width = arrow_edge_pass_width(*stroke_width) * transform.points_per_pixel()
                + 2.0 * SELECTION_HALO_PADDING;

            for index in 0..points.len() {
                painter.line_segment(
                    [points[index], points[(index + 1) % points.len()]],
                    Stroke::new(width, color),
                );
            }
            for point in points {
                painter.circle_filled(point, width / 2.0, color);
            }
        }
        Annotation::Text {
            position,
            content,
            font_size,
            rotation_radians,
            ..
        } => {
            let Some(text_box) = measure_text_box(content, *font_size) else {
                return;
            };
            let centre = text_box.pivot_at(*position);
            let corners = [
                [0.0, 0.0],
                [text_box.size[0], 0.0],
                [text_box.size[0], text_box.size[1]],
                [0.0, text_box.size[1]],
            ]
            .map(|corner| {
                let point = [position[0] + corner[0], position[1] + corner[1]];
                Pos2::from(transform.image_to_screen(rotate_about(
                    point,
                    centre,
                    *rotation_radians,
                )))
            });
            for index in 0..corners.len() {
                painter.line_segment(
                    [corners[index], corners[(index + 1) % corners.len()]],
                    Stroke::new(SELECTION_HALO_PADDING, color),
                );
            }
        }
        Annotation::Rectangle {
            rect, stroke_width, ..
        }
        | Annotation::Ellipse {
            rect, stroke_width, ..
        } => paint_box_halo(
            painter,
            transform,
            *rect,
            *stroke_width,
            matches!(annotation, Annotation::Ellipse { .. }),
            color,
        ),
        Annotation::Blur { rect, .. } | Annotation::Spotlight { rect } => {
            let corners = rect
                .corners()
                .map(|point| Pos2::from(transform.image_to_screen(point)));
            painter.add(Shape::closed_line(
                corners.to_vec(),
                Stroke::new(SELECTION_HALO_PADDING, color),
            ));
        }
        Annotation::Callout {
            anchor,
            head,
            content,
            font_size,
            ..
        } => {
            let Some(geometry) = callout_geometry(*anchor, *head, content, *font_size) else {
                return;
            };
            let box_size = geometry.layout.bounds.size;
            let corners = [
                [0.0, 0.0],
                [box_size[0], 0.0],
                [box_size[0], box_size[1]],
                [0.0, box_size[1]],
            ]
            .map(|corner| {
                Pos2::from(transform.image_to_screen([
                    geometry.position[0] + corner[0],
                    geometry.position[1] + corner[1],
                ]))
            });
            for index in 0..corners.len() {
                painter.line_segment(
                    [corners[index], corners[(index + 1) % corners.len()]],
                    Stroke::new(SELECTION_HALO_PADDING, color),
                );
            }
            if let Some(arrow) = geometry.arrow.as_ref() {
                let points = arrow
                    .points
                    .map(|point| Pos2::from(transform.image_to_screen(point)));
                let width = arrow_edge_pass_width(callout_stroke_width(*font_size))
                    * transform.points_per_pixel()
                    + 2.0 * SELECTION_HALO_PADDING;
                paint_round_stroke(painter, &points, Stroke::new(width, color));
            }
        }
        Annotation::Highlight { .. } => {}
    }
}

/// Paint the halo around a rectangle or ellipse selection.
fn paint_box_halo(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    rect: AnnotationRect,
    stroke_width: f32,
    ellipse: bool,
    color: Color32,
) {
    if rect.is_empty() {
        return;
    }
    let points: Vec<Pos2> = if ellipse {
        ellipse_contour(rect.centre(), [rect.width() * 0.5, rect.height() * 0.5])
    } else {
        rect.corners().to_vec()
    }
    .iter()
    .map(|point| Pos2::from(transform.image_to_screen(*point)))
    .collect();
    let width = ink_stroke_width(stroke_width) * transform.points_per_pixel()
        + 2.0 * SELECTION_HALO_PADDING;
    painter.add(Shape::closed_line(points, Stroke::new(width, color)));
}

/// Paint the handles of the selected annotation.
pub(super) fn paint_selection_handles(
    painter: &egui::Painter,
    state: &EditorState,
    transform: &ViewportTransform,
) {
    let Some(index) = state.selected_annotation_index() else {
        return;
    };
    let Some(annotation) = state.displayed_annotation(index) else {
        return;
    };
    let fill = overlay_color(SELECTION_HANDLE_FILL);
    let outline = overlay_color(SELECTION_HANDLE_OUTLINE);

    let handles: Vec<[f32; 2]> = match annotation {
        Annotation::Arrow { start, end, .. } => vec![*start, *end],
        Annotation::Text { .. } => {
            EditorState::text_rotation_handle(annotation, transform.points_per_pixel())
                .into_iter()
                .collect()
        }
        Annotation::Rectangle { rect, .. }
        | Annotation::Ellipse { rect, .. }
        | Annotation::Blur { rect, .. }
        | Annotation::Spotlight { rect } => rect.corners().to_vec(),
        Annotation::Callout { head, .. } => vec![*head],
        Annotation::Highlight { .. } => Vec::new(),
    };

    for point in handles {
        let center = Pos2::from(transform.image_to_screen(point));
        painter.circle_filled(center, SELECTION_HANDLE_RADIUS, fill);
        painter.circle_stroke(
            center,
            SELECTION_HANDLE_RADIUS,
            Stroke::new(SELECTION_HANDLE_OUTLINE_WIDTH, outline),
        );
    }
}

/// Paint the accent frame and corner handles of the selected image layer.
pub(super) fn paint_layer_selection(
    painter: &egui::Painter,
    state: &EditorState,
    transform: &ViewportTransform,
) {
    let Some(id) = state.selected_layer_id() else {
        return;
    };
    let Some(layer) = state.document.layer_by_id(id) else {
        return;
    };
    if !layer.visible {
        return;
    }
    let Some(rect) = state.displayed_layer_rect(id) else {
        return;
    };

    let accent = crate::theme::tokens(painter.ctx()).accent;
    let points: Vec<Pos2> = rect
        .corners()
        .iter()
        .map(|point| Pos2::from(transform.image_to_screen(*point)))
        .collect();
    painter.add(Shape::closed_line(
        points,
        Stroke::new(SELECTION_LAYER_FRAME_WIDTH, accent),
    ));

    let fill = overlay_color(SELECTION_HANDLE_FILL);
    for point in rect.corners() {
        let center = Pos2::from(transform.image_to_screen(point));
        painter.rect_filled(
            Rect::from_center_size(center, Vec2::splat(SELECTION_LAYER_HANDLE_SIZE)),
            SELECTION_LAYER_HANDLE_RADIUS,
            fill,
        );
        painter.rect_stroke(
            Rect::from_center_size(center, Vec2::splat(SELECTION_LAYER_HANDLE_SIZE)),
            SELECTION_LAYER_HANDLE_RADIUS,
            Stroke::new(SELECTION_HANDLE_OUTLINE_WIDTH, accent),
            egui::StrokeKind::Outside,
        );
    }
}

pub(super) fn paint_active_draft(
    painter: &egui::Painter,
    state: &EditorState,
    transform: &ViewportTransform,
    inline_layout: Option<&TextLayout>,
    inline_range: Option<egui::text::CCursorRange>,
) {
    match &state.active_draft {
        Some(ActiveDraft::Arrow(draft)) => paint_arrow(
            painter,
            transform,
            draft.start,
            draft.end,
            state.active_color,
            state.stroke_width,
        ),
        Some(ActiveDraft::Highlight(draft)) => paint_highlight(
            painter,
            transform,
            &draft.points,
            state.active_color,
            state.highlight_width,
        ),
        Some(ActiveDraft::BoxDraw(draft)) => {
            if draft.rect.is_empty() {
                return;
            }
            match draft.tool {
                ToolKind::Rectangle if draft.modifiers.option => {
                    paint_effect_outline(painter, transform, draft.rect);
                }
                ToolKind::Rectangle => paint_box_shape(
                    painter,
                    transform,
                    draft.rect,
                    state.active_color,
                    state.rectangle_stroke_width,
                    draft.modifiers.command,
                    false,
                ),
                ToolKind::Ellipse => paint_box_shape(
                    painter,
                    transform,
                    draft.rect,
                    state.active_color,
                    state.ellipse_stroke_width,
                    draft.modifiers.command,
                    true,
                ),
                ToolKind::Blur => paint_effect_outline(painter, transform, draft.rect),
                ToolKind::Select
                | ToolKind::Arrow
                | ToolKind::Highlight
                | ToolKind::Text
                | ToolKind::Callout
                | ToolKind::Crop
                | ToolKind::Resize => {}
            }
        }
        Some(ActiveDraft::CalloutDraw(draft)) => {
            paint_arrow(
                painter,
                transform,
                draft.anchor,
                draft.head,
                state.active_color,
                callout_stroke_width(state.callout_font_size),
            );
        }
        Some(ActiveDraft::Text(draft)) => {
            let color = draft
                .editing
                .as_ref()
                .map_or(state.active_color, |edit| edit.color);
            let Some(layout) = inline_layout else {
                return;
            };
            let position = draft.top_left(layout);
            let rotation_radians = draft.rotation_radians();
            if draft.content.is_empty() {
                paint_inline_hint(painter, transform, position, layout, rotation_radians);
            } else {
                paint_text_layout(
                    painter,
                    transform,
                    position,
                    layout,
                    color,
                    rotation_radians,
                );
            }
            if let Some((anchor, head)) = draft.callout() {
                let geometry = callout_geometry_with_layout(anchor, head, layout, layout.font_size);
                if let Some(arrow) = geometry.arrow.as_ref() {
                    paint_arrow_geometry(
                        painter,
                        transform,
                        arrow,
                        color,
                        callout_stroke_width(layout.font_size),
                    );
                }
            }
            if let Some(range) = inline_range {
                paint_inline_cursor(
                    painter,
                    transform,
                    position,
                    layout,
                    rotation_radians,
                    range,
                    crate::theme::tokens(painter.ctx()),
                );
            }
        }
        Some(ActiveDraft::Crop { .. })
        | Some(
            ActiveDraft::AnnotationDrag { .. }
            | ActiveDraft::SizeEdit { .. }
            | ActiveDraft::LayerDrag { .. },
        )
        | None => {}
    }
}

/// Fill the arrow polygon, then stroke its outline, in one color.
fn paint_arrow_pass(
    painter: &egui::Painter,
    points: &[Pos2; 7],
    color: Color32,
    outline_width: f32,
) {
    let mut mesh = egui::Mesh::default();
    for point in points {
        mesh.colored_vertex(*point, color);
    }
    for [a, b, c] in ARROW_TRIANGLES {
        mesh.add_triangle(a, b, c);
    }
    painter.add(Shape::mesh(mesh));

    for index in 0..points.len() {
        painter.line_segment(
            [points[index], points[(index + 1) % points.len()]],
            Stroke::new(outline_width, color),
        );
    }
    for point in points {
        painter.circle_filled(*point, outline_width / 2.0, color);
    }
}

pub(super) fn paint_arrow(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    start: [f32; 2],
    end: [f32; 2],
    color: [u8; 4],
    stroke_width: f32,
) {
    let Some(geometry) = compute_arrow_geometry(start, end, stroke_width) else {
        return;
    };
    paint_arrow_geometry(painter, transform, &geometry, color, stroke_width);
}

/// Paint one arrow polygon from the geometry the export uses.
fn paint_arrow_geometry(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    geometry: &minisnap_core::render::ArrowGeometry,
    color: [u8; 4],
    stroke_width: f32,
) {
    let ink = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
    let edge = contrast_edge(color);
    let edge_color = Color32::from_rgba_unmultiplied(edge[0], edge[1], edge[2], edge[3]);
    let points = geometry
        .points
        .map(|point| Pos2::from(transform.image_to_screen(point)));
    let points_per_pixel = transform.points_per_pixel();

    paint_arrow_pass(
        painter,
        &points,
        edge_color,
        arrow_edge_pass_width(stroke_width) * points_per_pixel,
    );
    paint_arrow_pass(
        painter,
        &points,
        ink,
        ARROW_OUTLINE_WIDTH * points_per_pixel,
    );
}

pub(super) fn paint_highlight(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    points: &[[f32; 2]],
    color: [u8; 4],
    stroke_width: f32,
) {
    let width = (stroke_width * transform.points_per_pixel()).max(1.0);
    let stroke_color =
        Color32::from_rgba_unmultiplied(color[0], color[1], color[2], HIGHLIGHT_ALPHA);
    let mut screen_points: Vec<Pos2> = Vec::with_capacity(points.len());
    for point in points {
        let screen = Pos2::from(transform.image_to_screen(*point));
        if screen_points
            .last()
            .is_none_or(|last| last.distance(screen) >= HIGHLIGHT_SCREEN_EPSILON)
        {
            screen_points.push(screen);
        }
    }

    let Some(&end) = screen_points.last() else {
        return;
    };
    if screen_points.len() == 1 {
        painter.circle_filled(end, width * 0.5, stroke_color);
        return;
    }

    let radius = width * 0.5;
    let feather = highlight_feather(painter.ctx());
    let polyline_length: f32 = screen_points
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).length())
        .sum();
    if feather > 0.0 && polyline_length < feather {
        // The body and both caps would feather into each other; one disc keeps
        // the translucent ink blended once at the joint.
        let middle = screen_points[0] + (end - screen_points[0]) * 0.5;
        painter.circle_filled(middle, radius, stroke_color);
        return;
    }
    if feather > 0.0 && radius < 2.0 * feather {
        // A cap this thin folds into its own feather inset; a plain line is
        // closer to the exported round stroke than a broken cap.
        painter.add(Shape::line(screen_points, Stroke::new(width, stroke_color)));
        return;
    }

    let start = screen_points[0];
    let start_toward = screen_points[1];
    let end_toward = screen_points[screen_points.len() - 2];
    pull_back_highlight_ends(&mut screen_points, feather);
    painter.add(Shape::line(screen_points, Stroke::new(width, stroke_color)));

    let start_cap = highlight_cap(start, start_toward, radius);
    let end_cap = highlight_cap(end, end_toward, radius);
    if convex_polygons_intersect(&start_cap, &end_cap) {
        if start == end {
            painter.add(Shape::convex_polygon(start_cap, stroke_color, Stroke::NONE));
        } else {
            let normal = end - start;
            let middle = start + normal * 0.5;
            for piece in [
                clip_convex_polygon(&start_cap, middle, normal),
                clip_convex_polygon(&end_cap, middle, -normal),
            ] {
                painter.add(Shape::convex_polygon(piece, stroke_color, Stroke::NONE));
            }
        }
    } else {
        for cap in [start_cap, end_cap] {
            painter.add(Shape::convex_polygon(cap, stroke_color, Stroke::NONE));
        }
    }
}

/// Feather width in logical points that `ctx`'s tessellator antialiases one
/// edge with.
fn highlight_feather(ctx: &egui::Context) -> f32 {
    let pixels_per_point = ctx.pixels_per_point();
    ctx.tessellation_options(|options| {
        if options.feathering {
            options.feathering_size_in_pixels / pixels_per_point
        } else {
            0.0
        }
    })
}

/// Pull both body ends inward by half the feather epaint adds to an open line.
///
/// epaint anti-aliases an open line by extruding its ends outward by the whole
/// feather, while a convex fill fades half a feather around its edge. Moving
/// the body ends back by half the feather makes the two ramps cross-fade over
/// the same interval instead of stacking, so the translucent ink is blended
/// once. A one-segment stroke caps each pull at a quarter of its length so the
/// body never shrinks to nothing between the caps.
fn pull_back_highlight_ends(points: &mut [Pos2], feather: f32) {
    if feather <= 0.0 {
        return;
    }

    let last = points.len() - 1;
    let shift = feather / 2.0;
    let single_segment = last == 1;
    let share = if single_segment { 0.25 } else { 0.5 };
    let start_segment = (points[1] - points[0]).length();
    let end_segment = (points[last] - points[last - 1]).length();
    let start_pull = shift.min(start_segment * share);
    let end_pull = shift.min(end_segment * share);

    let start_direction = (points[1] - points[0]) / start_segment;
    let end_direction = (points[last - 1] - points[last]) / end_segment;
    points[0] += start_direction * start_pull;
    points[last] += end_direction * end_pull;
}

/// Points of one convex half-disc end cap, centred on `end` and facing away
/// from `toward`.
///
/// The flat diameter lies through `end` perpendicular to the `end`→`toward`
/// segment, so it matches the body's end edge. Every vertex sits `radius`
/// from `end`; the closing chord forms the diameter and the arc bulges
/// outwards. The points run clockwise, epaint's preferred fill winding.
/// Callers pass distinct neighbours, at least [`HIGHLIGHT_SCREEN_EPSILON`]
/// apart, so there is always a direction.
fn highlight_cap(end: Pos2, toward: Pos2, radius: f32) -> Vec<Pos2> {
    let outward = -(toward - end).normalized();
    let normal = outward.rot90();

    (0..=HIGHLIGHT_CAP_ARC_STEPS)
        .map(|step| {
            let angle = std::f32::consts::PI * step as f32 / HIGHLIGHT_CAP_ARC_STEPS as f32;
            end + normal * (radius * angle.cos()) + outward * (radius * angle.sin())
        })
        .collect()
}

/// Whether two convex polygons share area.
fn convex_polygons_intersect(left: &[Pos2], right: &[Pos2]) -> bool {
    !has_separating_axis(left, right) && !has_separating_axis(right, left)
}

/// Whether an edge normal of `polygon` separates it from `other`.
fn has_separating_axis(polygon: &[Pos2], other: &[Pos2]) -> bool {
    (0..polygon.len()).any(|index| {
        let edge = polygon[(index + 1) % polygon.len()] - polygon[index];
        let axis = edge.rot90();
        let (left_min, left_max) = projected_range(polygon, axis);
        let (right_min, right_max) = projected_range(other, axis);
        left_max < right_min || right_max < left_min
    })
}

/// Smallest and largest projection of `points` onto `axis`.
fn projected_range(points: &[Pos2], axis: Vec2) -> (f32, f32) {
    points
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(min, max), point| {
            let projection = point.x * axis.x + point.y * axis.y;
            (min.min(projection), max.max(projection))
        })
}

/// Clip a convex polygon to `points` on the `normal` side of `origin`.
///
/// Sutherland-Hodgman against one half-plane; the result stays convex and
/// keeps the input winding.
fn clip_convex_polygon(points: &[Pos2], origin: Pos2, normal: Vec2) -> Vec<Pos2> {
    let Some(&last) = points.last() else {
        return Vec::new();
    };
    let signed_distance = |point: Pos2| (point - origin).dot(normal);

    let mut clipped = Vec::with_capacity(points.len() + 2);
    let mut previous = last;
    let mut previous_distance = signed_distance(previous);
    for &current in points {
        let current_distance = signed_distance(current);
        let previous_inside = previous_distance <= 0.0;
        let current_inside = current_distance <= 0.0;
        if previous_inside != current_inside {
            let fraction = previous_distance / (previous_distance - current_distance);
            let intersection = previous + (current - previous) * fraction;
            if clipped.last() != Some(&intersection) {
                clipped.push(intersection);
            }
        }
        if current_inside && clipped.last() != Some(&current) {
            clipped.push(current);
        }
        previous = current;
        previous_distance = current_distance;
    }
    clipped
}

pub(super) fn paint_text(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    position: [f32; 2],
    content: &str,
    color: [u8; 4],
    font_size: f32,
    rotation_radians: f32,
) {
    let Some(layout) = layout_text(content, font_size) else {
        return;
    };
    paint_text_layout(
        painter,
        transform,
        position,
        &layout,
        color,
        rotation_radians,
    );
}

/// Paint one laid-out label at the same glyph positions the export uses.
fn paint_text_layout(
    painter: &egui::Painter,
    transform: &ViewportTransform,
    position: [f32; 2],
    layout: &TextLayout,
    color: [u8; 4],
    rotation_radians: f32,
) {
    let points_per_pixel = transform.points_per_pixel();
    let pivot = layout.bounds.pivot_at(position);
    let size = (egui_text_size(layout.font_size) * points_per_pixel).max(1.0);
    let ink = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
    let edge = contrast_edge(color);
    let edge_color = Color32::from_rgba_unmultiplied(edge[0], edge[1], edge[2], edge[3]);
    let reach = text_edge_reach(layout.font_size) * points_per_pixel;
    let steps = TEXT_EDGE_RING_STEPS as f32;

    let mut prepared = Vec::new();
    for glyph in &layout.glyphs {
        let Some(display) = glyph
            .display_char
            .filter(|character| !character.is_whitespace())
        else {
            continue;
        };
        let galley = painter.layout_no_wrap(display.to_string(), annotation_font(size), ink);
        let Some(glyph_ink) = galley.rows.first().and_then(|row| row.glyphs.first()) else {
            continue;
        };
        let local = glyph_ink.pos.to_vec2();
        let baseline = [
            position[0] + glyph.x,
            position[1] + layout.baseline(glyph.line),
        ];
        let origin_image = [
            baseline[0] - local.x / points_per_pixel,
            baseline[1] - local.y / points_per_pixel,
        ];
        let ink_rect = Rect::from_min_size(
            glyph_ink.pos + glyph_ink.uv_rect.offset,
            glyph_ink.uv_rect.size,
        );
        let corners = [
            [ink_rect.min.x, ink_rect.min.y],
            [ink_rect.max.x, ink_rect.min.y],
            [ink_rect.max.x, ink_rect.max.y],
            [ink_rect.min.x, ink_rect.max.y],
        ]
        .map(|corner| {
            Pos2::from(transform.image_to_screen(rotate_about(
                [
                    origin_image[0] + corner[0] / points_per_pixel,
                    origin_image[1] + corner[1] / points_per_pixel,
                ],
                pivot,
                rotation_radians,
            )))
        });
        if !Rect::from_points(&corners)
            .expand(reach)
            .intersects(painter.clip_rect())
        {
            continue;
        }
        let origin = transform.image_to_screen(rotate_about(origin_image, pivot, rotation_radians));
        prepared.push((Pos2::from(origin), galley));
    }

    let paint_copy = |position: Pos2, galley: Arc<egui::Galley>, color: Color32| {
        let mut shape = egui::epaint::TextShape::new(position, galley, color);
        shape.override_text_color = Some(color);
        shape.angle = rotation_radians;
        painter.add(Shape::Text(shape));
    };

    // Every contrast ring goes below every glyph so a neighbouring edge cannot
    // cover ink already painted.
    for step in 0..TEXT_EDGE_RING_STEPS {
        let angle = step as f32 * std::f32::consts::TAU / steps;
        let offset = Vec2::new(angle.cos() * reach, angle.sin() * reach);
        for (origin, galley) in &prepared {
            paint_copy(*origin + offset, galley.clone(), edge_color);
        }
    }
    for (origin, galley) in prepared {
        paint_copy(origin, galley, ink);
    }
}

#[cfg(test)]
#[path = "paint_tests.rs"]
mod tests;
