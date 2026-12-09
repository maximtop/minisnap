use std::time::Instant;

use egui::{Color32, Pos2, Rect, Sense, Vec2};
use minisnap_core::document::{Annotation, AnnotationRect, ImageLayer};
use minisnap_core::render::layer_pixel_coverage;

use crate::document_texture::EditorTextures;
use crate::editor_state::{EditorState, ViewportTransform, scroll_pan};

use super::EditorAction;
use super::crop::{active_crop_rect, crop_selection_rect, draw_crop_controls, paint_crop_overlay};
use super::input::handle_pointer;
use super::paint::{
    is_live_effect_drag, paint_active_draft, paint_arrow, paint_box_shape, paint_callout,
    paint_effect_outline, paint_highlight, paint_layer_selection, paint_selection_halo,
    paint_selection_handles, paint_text,
};
use super::status::draw_canvas_status;
use super::text_edit::{draw_inline_text, inline_draft_layout, update_inline_ime_cursor};

/// Screen radius that makes an annotation selectable, in logical points.
const SELECTION_HIT_RADIUS: f32 = 8.0;

/// Side of one square of the checkerboard behind transparent pixels, in points.
const CHECKER_CELL_POINTS: f32 = 8.0;

/// Zoom factor applied by the toolbar and keyboard zoom controls.
pub(super) const ZOOM_STEP: f32 = 1.2;

/// The two-by-two checker texture, anchored to the image when painted.
fn checker_image(tokens: &crate::theme::Tokens) -> egui::ColorImage {
    let mut image = egui::ColorImage::new([2, 2], tokens.checker_light);
    image.pixels[1] = tokens.checker_dark;
    image.pixels[2] = tokens.checker_dark;
    image
}

fn checker_texture(ctx: &egui::Context, tokens: &crate::theme::Tokens) -> egui::TextureHandle {
    let id = egui::Id::new(("minisnap_checker", tokens.theme == egui::Theme::Dark));
    if let Some(texture) = ctx.data(|data| data.get_temp::<egui::TextureHandle>(id)) {
        return texture;
    }

    let texture = ctx.load_texture(
        "minisnap_checker",
        checker_image(tokens),
        egui::TextureOptions {
            wrap_mode: egui::TextureWrapMode::Repeat,
            ..egui::TextureOptions::NEAREST
        },
    );
    ctx.data_mut(|data| data.insert_temp(id, texture.clone()));
    texture
}

/// Paint the transparency checkerboard of the given theme behind an image.
///
/// One repeating texture is anchored to the image, so the cost stays constant
/// while the view moves.
fn paint_checkerboard(
    painter: &egui::Painter,
    image_rect: egui::Rect,
    tokens: &crate::theme::Tokens,
) {
    if image_rect.intersect(painter.clip_rect()).is_negative() {
        return;
    }

    let texture = checker_texture(painter.ctx(), tokens);
    let uv = egui::Rect::from_min_size(
        Pos2::ZERO,
        Vec2::new(
            image_rect.width() / (2.0 * CHECKER_CELL_POINTS),
            image_rect.height() / (2.0 * CHECKER_CELL_POINTS),
        ),
    );
    painter.image(texture.id(), image_rect, uv, Color32::WHITE);
}

pub(super) fn draw_canvas(
    ctx: &egui::Context,
    state: &mut EditorState,
    textures: &EditorTextures,
    scale_factor: f32,
    fit_requested: bool,
    now: Instant,
    action: &mut EditorAction,
) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE)
        .show(ctx, |ui| {
            let rect = ui.max_rect();
            state.set_last_canvas_size([rect.width(), rect.height()]);

            if state.apply_initial_zoom_if_pending([rect.width(), rect.height()], scale_factor) {
                ui.ctx().request_repaint();
            }

            if fit_requested {
                state.fit_to_canvas([rect.width(), rect.height()], scale_factor);
            }

            let response = ui.allocate_rect(rect, Sense::click_and_drag());
            crate::widget_record::record_widget("canvas", &response);
            let input_transform = ViewportTransform::new(
                [rect.min.x, rect.min.y],
                [rect.width(), rect.height()],
                [state.document.width(), state.document.height()],
                state.zoom,
                state.pan,
                scale_factor,
            );

            handle_scroll(
                ctx,
                &response,
                state,
                [rect.width(), rect.height()],
                scale_factor,
            );
            handle_pointer(ui, &response, state, &input_transform);
            let inline_range = draw_inline_text(ui, state, &input_transform);

            let transform = ViewportTransform::new(
                [rect.min.x, rect.min.y],
                [rect.width(), rect.height()],
                [state.document.width(), state.document.height()],
                state.zoom,
                state.pan,
                scale_factor,
            );
            let inline_layout = inline_draft_layout(state);
            update_inline_ime_cursor(ctx, state, &transform, inline_layout.as_ref(), inline_range);
            let painter = ui.painter_at(rect);
            let tokens = crate::theme::tokens(ctx);

            painter.rect_filled(rect, 0.0, tokens.canvas);

            let image_rect = image_rect_of(&transform);
            crate::widget_record::record_widget_rect("image", image_rect);
            paint_checkerboard(&painter, image_rect, tokens);
            let image_painter = ui.painter_at(image_rect.intersect(rect));
            let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
            paint_document_pixels(&painter, state, textures, &transform, image_rect, uv);

            paint_document(&image_painter, state, &transform);
            paint_layer_selection(&painter, state, &transform);
            paint_active_draft(
                &painter,
                state,
                &transform,
                inline_layout.as_ref(),
                inline_range,
            );
            paint_selection_handles(&painter, state, &transform);

            let crop = active_crop_rect(state);
            if let Some(crop) = crop {
                paint_crop_overlay(&image_painter, crop, &transform);
            }

            let status_rect = draw_canvas_status(ctx, state, rect, now, action);
            if let Some(crop) = crop {
                draw_crop_controls(
                    ctx,
                    rect,
                    crop_selection_rect(crop, &transform),
                    crop,
                    state,
                    status_rect,
                );
            }
        });
}

/// Paint the composite frame or, without one, the visible layer textures.
///
/// A composite built for another canvas size is skipped, because the layer
/// edit that changed the size may land in this frame after the texture sync.
/// It keeps painting only while some visible layer has no texture yet; a new
/// composite or the layer textures replace it as soon as either is drawable.
/// A layer drag that has travelled paints the live layers too.
fn paint_document_pixels(
    painter: &egui::Painter,
    state: &EditorState,
    textures: &EditorTextures,
    transform: &ViewportTransform,
    image_rect: Rect,
    uv: Rect,
) {
    let canvas_size = [state.document.width(), state.document.height()];
    let layers_drawable = state.document.layers().iter().all(|layer| {
        !layer.visible || layer.rect.is_empty() || textures.layer_id(layer.id).is_some()
    });
    if let Some(composite) = textures.composite
        && !state.is_layer_drag_travelled()
        && (composite.canvas_size == canvas_size || !layers_drawable)
    {
        painter.image(composite.id, image_rect, uv, Color32::WHITE);
        return;
    }

    for layer in state.document.layers() {
        if !layer.visible {
            continue;
        }
        let Some(rect) = layer_paint_rect(state, layer) else {
            continue;
        };
        if rect.is_empty() {
            continue;
        }
        let min = Pos2::from(transform.image_to_screen(rect.min));
        let max = Pos2::from(transform.image_to_screen(rect.max));
        let screen_rect = Rect::from_min_max(min, max);
        let texture = textures.layer_id(layer.id).unwrap_or(textures.placeholder);
        painter.image(texture, screen_rect, uv, Color32::WHITE);
    }

    // While the composite is withheld during a drag, keep the effect areas
    // visible as outlines so the live layers still show where they apply.
    if state.needs_composite_texture() {
        for annotation in &state.document.annotations {
            if let Annotation::Blur { rect, .. } | Annotation::Spotlight { rect } = annotation {
                paint_effect_outline(painter, transform, *rect);
            }
        }
    }
}

/// Image rectangle one layer paints over.
///
/// A live transform keeps the fractional rectangle, so the dragged edge follows
/// the pointer. The committed raster instead covers the integer pixels export
/// composites, which is also the raster size the preview was built at.
fn layer_paint_rect(state: &EditorState, layer: &ImageLayer) -> Option<AnnotationRect> {
    if state.is_layer_transforming(layer.id) {
        return state.displayed_layer_rect(layer.id);
    }
    let (x, y, width, height) = layer_pixel_coverage(layer.rect)?;
    Some(AnnotationRect {
        min: [x as f32, y as f32],
        max: [
            (x + i64::from(width)) as f32,
            (y + i64::from(height)) as f32,
        ],
    })
}

fn paint_document(painter: &egui::Painter, state: &EditorState, transform: &ViewportTransform) {
    for index in 0..state.document.annotations.len() {
        let Some(annotation) = state.displayed_annotation(index) else {
            continue;
        };
        if state.selected_annotation_index() == Some(index) {
            paint_selection_halo(painter, transform, annotation);
        }
        match annotation {
            Annotation::Arrow {
                start,
                end,
                color,
                stroke_width,
            } => paint_arrow(painter, transform, *start, *end, *color, *stroke_width),
            Annotation::Highlight {
                points,
                color,
                stroke_width,
            } => paint_highlight(painter, transform, points, *color, *stroke_width),
            Annotation::Text {
                position,
                content,
                color,
                font_size,
                rotation_radians,
            } => paint_text(
                painter,
                transform,
                *position,
                content,
                *color,
                *font_size,
                *rotation_radians,
            ),
            Annotation::Rectangle {
                rect,
                color,
                stroke_width,
                filled,
            } => paint_box_shape(
                painter,
                transform,
                *rect,
                *color,
                *stroke_width,
                *filled,
                false,
            ),
            Annotation::Ellipse {
                rect,
                color,
                stroke_width,
                filled,
            } => paint_box_shape(
                painter,
                transform,
                *rect,
                *color,
                *stroke_width,
                *filled,
                true,
            ),
            Annotation::Callout {
                anchor,
                head,
                content,
                color,
                font_size,
            } => paint_callout(
                painter, transform, *anchor, *head, content, *color, *font_size,
            ),
            Annotation::Blur { rect, .. } | Annotation::Spotlight { rect } => {
                if is_live_effect_drag(state, index) || state.is_pending_effect(index) {
                    paint_effect_outline(painter, transform, *rect);
                }
            }
        }
    }
}

fn handle_scroll(
    ctx: &egui::Context,
    response: &egui::Response,
    state: &mut EditorState,
    canvas_size: [f32; 2],
    scale_factor: f32,
) {
    if !response.hovered() {
        return;
    }

    let (scroll, pinch) = ctx.input(|input| (input.smooth_scroll_delta, input.zoom_delta()));
    if (pinch - 1.0).abs() > f32::EPSILON {
        state.zoom_by(pinch);
    } else if scroll.x.abs() > f32::EPSILON || scroll.y.abs() > f32::EPSILON {
        let transform = ViewportTransform::new(
            [0.0, 0.0],
            canvas_size,
            [state.document.width(), state.document.height()],
            state.zoom,
            state.pan,
            scale_factor,
        );
        state.pan = scroll_pan(
            state.pan,
            [scroll.x, scroll.y],
            canvas_size,
            transform.logical_image_size(),
        );
    }
}

/// Screen rectangle that the image occupies.
pub(super) fn image_rect_of(transform: &ViewportTransform) -> Rect {
    let logical_size = transform.logical_image_size();
    Rect::from_min_size(
        Pos2::new(transform.origin[0], transform.origin[1]),
        Vec2::new(logical_size[0], logical_size[1]),
    )
}

/// Image-space hit tolerance for the current zoom.
pub(super) fn selection_tolerance(transform: &ViewportTransform) -> f32 {
    SELECTION_HIT_RADIUS / transform.points_per_pixel().max(f32::EPSILON)
}

#[cfg(test)]
#[path = "canvas_tests.rs"]
mod tests;
