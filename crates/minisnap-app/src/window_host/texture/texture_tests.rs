use std::sync::Arc;

use image::{Rgba, RgbaImage};
use minisnap_core::config::UploadDestination;
use minisnap_core::document::{
    Annotation, AnnotationRect, EditCommand, ImageDocument, ImageLayer, LayerId,
};

use super::super::test_helpers::{
    editor_state, host_key_prompt, onboarding_window_state, prefs_state,
};
use super::layers::layer_preview_size;
use super::*;
use crate::document_texture::{EditorTextures, TextureJobId};
use crate::editor_state::{SelectedItem, TextureKey};

/// Texture a frame paints for one visible layer.
fn layer_texture(textures: &EditorTextures, id: LayerId) -> egui::TextureId {
    textures
        .layer_id(id)
        .expect("the layer has an uploaded texture")
}

/// Texture a frame paints as its document.
fn painted_texture(textures: &EditorTextures) -> egui::TextureId {
    textures
        .composite
        .map(|composite| composite.id)
        .unwrap_or_else(|| {
            textures
                .layers
                .values()
                .next()
                .copied()
                .unwrap_or(textures.placeholder)
        })
}

/// Colour image a frame uploaded for one texture id.
fn uploaded_color_image(
    output: &egui::FullOutput,
    texture_id: egui::TextureId,
) -> Option<&egui::ColorImage> {
    let (_, delta) = output
        .textures_delta
        .set
        .iter()
        .find(|(id, _)| *id == texture_id)?;
    match &delta.image {
        egui::ImageData::Color(image) => Some(image.as_ref()),
        egui::ImageData::Font(_) => None,
    }
}

/// Texture key for a revision with no omitted effect.
fn key(revision: u64) -> TextureKey {
    TextureKey {
        revision,
        omitted_effect: None,
    }
}

/// Colour image used where a test only needs some converted pixels.
fn test_color_image() -> egui::ColorImage {
    egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 0, 0, 0])
}

fn sync_frame(
    ctx: &egui::Context,
    max_side: usize,
    state: &mut EditorState,
    texture: &mut DocumentTextureState,
) -> (EditorTextures, egui::FullOutput) {
    let mut sync_budget = SYNC_TEXTURE_PIXELS;
    crate::test_support::frame_output(ctx, max_side, |ctx| {
        sync_document_texture(ctx, state, texture, &mut sync_budget)
    })
}

fn rect(min: [f32; 2], max: [f32; 2]) -> AnnotationRect {
    AnnotationRect::from_corners(min, max).expect("the test corners are finite")
}

fn spotlight(min: [f32; 2], max: [f32; 2]) -> Annotation {
    Annotation::Spotlight {
        rect: rect(min, max),
    }
}

fn add_layer(state: &mut EditorState, bounds: AnnotationRect) -> LayerId {
    let width = bounds.width().max(1.0) as u32;
    let height = bounds.height().max(1.0) as u32;
    let pixels = Arc::new(RgbaImage::from_pixel(width, height, Rgba([7, 8, 9, 255])));
    let name = state.document.next_layer_name();
    state
        .document
        .apply(EditCommand::AddLayer {
            pixels,
            rect: bounds,
            name,
        })
        .expect("the layer is added");
    state
        .document
        .layers()
        .last()
        .expect("the added layer is last")
        .id
}

#[test]
fn test_sync_document_texture_uploads_a_layer_once_and_reuses_it() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let id = state.document.layers()[0].id;
    let mut texture = DocumentTextureState::default();

    let (first, first_output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let first_id = layer_texture(&first, id);
    assert!(
        first.composite.is_none(),
        "a plain document uses layer textures"
    );
    let uploaded =
        uploaded_color_image(&first_output, first_id).expect("the first frame uploads the layer");
    assert_eq!(uploaded.size, [40, 30]);

    let (second, second_output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(
        layer_texture(&second, id),
        first_id,
        "an unchanged frame keeps the layer texture"
    );
    assert!(
        uploaded_color_image(&second_output, first_id).is_none(),
        "an unchanged frame uploads nothing"
    );
    assert_eq!(texture.layers.len(), 1);
}

#[test]
fn test_sync_document_texture_skips_an_annotation_undo() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let id = state.document.layers()[0].id;
    let mut texture = DocumentTextureState::default();

    let (first, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let first_id = layer_texture(&first, id);

    state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Text {
            position: [1.0, 1.0],
            content: "t".to_string(),
            color: [0, 0, 0, 255],
            font_size: 12.0,
            rotation_radians: 0.0,
        }))
        .expect("the annotation is added");
    assert!(state.undo());
    assert_eq!(state.texture_key().revision, 0);

    let (second, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(layer_texture(&second, id), first_id);
    assert!(
        uploaded_color_image(&output, first_id).is_none(),
        "undoing an annotation must need no upload"
    );
}

#[test]
fn test_annotation_growth_reuses_the_layer_texture() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let id = state.document.layers()[0].id;
    let mut texture = DocumentTextureState::default();
    let (first, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let first_id = layer_texture(&first, id);

    assert!(
        state.commit_annotation(Annotation::Text {
            position: [30.0, 10.0],
            content: "HHHH".to_string(),
            color: [0, 0, 0, 255],
            font_size: 40.0,
            rotation_radians: 0.0,
        }),
        "the annotation grows the document"
    );
    assert!(state.document.width() > 40);

    let (second, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(
        layer_texture(&second, id),
        first_id,
        "growing the canvas moves the layer without re-uploading it"
    );
    assert!(
        uploaded_color_image(&output, first_id).is_none(),
        "no layer upload runs for an annotation growth"
    );
}

#[test]
fn test_sync_document_texture_uploads_the_cropped_flat_layer() {
    let ctx = egui::Context::default();
    let image = RgbaImage::from_fn(40, 30, |x, y| Rgba([x as u8, y as u8, 7, 255]));
    let mut state = EditorState::new(ImageDocument::new(image), Default::default());
    let mut texture = DocumentTextureState::default();
    let (initial, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let old_id = state.document.layers()[0].id;
    assert!(uploaded_color_image(&output, painted_texture(&initial)).is_some());

    state.active_draft = Some(crate::editor_state::ActiveDraft::Crop {
        draft: crate::editor_state::CropDraft {
            anchor: [3.0, 2.0],
            current: [13.0, 12.0],
        },
        drag: None,
    });
    state.confirm_crop().expect("the crop succeeds");

    let (textures, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let id = state.document.layers()[0].id;
    assert_ne!(id, old_id, "a crop creates a fresh layer identity");
    let uploaded = uploaded_color_image(&output, layer_texture(&textures, id))
        .expect("the cropped frame uploads the new layer");
    assert_eq!(uploaded.size, [10, 10]);
    assert_eq!(
        uploaded.pixels[0],
        egui::Color32::from_rgba_unmultiplied(3, 2, 7, 255)
    );
}

#[test]
fn test_layer_textures_cache_by_layer_id_and_skip_drag_uploads() {
    let ctx = egui::Context::default();
    let mut state = editor_state(100, 80);
    let base = state.document.layers()[0].id;
    let top = add_layer(&mut state, rect([60.0, 10.0], [90.0, 40.0]));
    let mut texture = DocumentTextureState::default();

    let (first, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let base_texture = layer_texture(&first, base);
    let top_texture = layer_texture(&first, top);
    assert!(first.composite.is_none());

    state.selection = Some(SelectedItem::Layer(top));
    state.begin_layer_drag(top, crate::editor_state::LayerGrip::Body, [70.0, 20.0]);
    state.update_layer_drag([80.0, 30.0]);
    let (during, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(during.composite.is_none());
    assert_eq!(during.layer_id(base), Some(base_texture));
    assert_eq!(during.layer_id(top), Some(top_texture));
    assert!(uploaded_color_image(&output, base_texture).is_none());
    assert!(uploaded_color_image(&output, top_texture).is_none());

    assert!(state.finish_layer_drag().expect("the drag commits"));
    let (after, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(after.layer_id(top), Some(top_texture));
    assert!(uploaded_color_image(&output, top_texture).is_none());

    state
        .document
        .apply(EditCommand::ReorderLayer {
            id: top,
            to_index: 0,
        })
        .expect("the layer moves to the bottom");
    let (reordered, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(reordered.layer_id(top), Some(top_texture));
    assert!(uploaded_color_image(&output, top_texture).is_none());

    state
        .document
        .apply(EditCommand::SetLayerVisibility {
            id: base,
            visible: false,
        })
        .expect("the base layer hides");
    let (hidden, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(hidden.layer_id(base).is_none());
    assert_eq!(hidden.layer_id(top), Some(top_texture));
    assert!(uploaded_color_image(&output, top_texture).is_none());
}

#[test]
fn test_layer_textures_retain_across_undo_and_evict_after_history_drops() {
    let ctx = egui::Context::default();
    let mut state = editor_state(100, 80);
    let top = add_layer(&mut state, rect([60.0, 10.0], [90.0, 40.0]));
    let mut texture = DocumentTextureState::default();

    let (first, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let top_texture = layer_texture(&first, top);

    state
        .document
        .apply(EditCommand::RemoveLayer { id: top })
        .expect("the top layer is removed");
    let (removed, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(
        removed.layer_id(top).is_none(),
        "a removed layer is not painted"
    );
    assert!(
        texture.layers.contains_key(&top),
        "the undo stack keeps the removed layer's texture"
    );

    assert!(state.undo());
    let (restored, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(restored.layer_id(top), Some(top_texture));
    assert!(
        uploaded_color_image(&output, top_texture).is_none(),
        "undo reuses the retained texture"
    );

    assert!(state.redo());
    let _ = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(texture.layers.contains_key(&top));

    state.document = state.document.snapshot_without_history();
    let _ = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(
        !texture.layers.contains_key(&top),
        "dropping the history evicts the unreachable texture"
    );
}

#[test]
fn test_composite_texture_falls_back_to_live_layers_during_layer_drag() {
    let ctx = egui::Context::default();
    let mut state = editor_state(100, 80);
    let top = add_layer(&mut state, rect([60.0, 10.0], [90.0, 40.0]));
    state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Blur {
            rect: rect([10.0, 10.0], [50.0, 50.0]),
            strength: 4.0,
        }))
        .expect("the blur is added");
    let mut texture = DocumentTextureState::default();

    let (first, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(
        first.composite.is_none(),
        "the first frame paints the live layers before the composite exists"
    );

    let key = state.texture_key();
    let job = texture.start_job(key);
    texture.apply_result(job, key, key, test_color_image());
    let (composite_frame, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let composite = composite_frame.composite.expect("the composite uploads");

    state.selection = Some(SelectedItem::Layer(top));
    state.begin_layer_drag(top, crate::editor_state::LayerGrip::Body, [70.0, 20.0]);
    let (pressed, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(
        pressed.composite,
        Some(composite),
        "a press without travel keeps the composite on screen"
    );

    state.mark_layer_drag_travelled();
    state.update_layer_drag([72.0, 22.0]);
    let (during, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(
        during.composite.is_none(),
        "a live layer drag falls back to the layer textures"
    );
    assert_eq!(during.layers.len(), 2);

    assert!(state.finish_layer_drag().expect("the drag commits"));
    let (after, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(
        after.composite,
        Some(composite),
        "the last baked frame stays visible while the worker rebuilds"
    );

    state
        .document
        .apply(EditCommand::ReorderLayer {
            id: top,
            to_index: 0,
        })
        .expect("the layer moves to the bottom");
    let (reordered, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(
        reordered.composite,
        Some(composite),
        "a reorder keeps the blur visible instead of flashing raw layers"
    );

    state
        .document
        .apply(EditCommand::SetLayerVisibility {
            id: top,
            visible: false,
        })
        .expect("the top layer hides");
    let (hidden, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(
        hidden.composite,
        Some(composite),
        "a visibility change keeps the blur visible too"
    );
}

#[test]
fn test_plain_document_releases_the_composite_and_drops_the_late_effect_reply() {
    let ctx = egui::Context::default();
    let mut state = editor_state(100, 80);
    assert!(state.commit_annotation(Annotation::Blur {
        rect: rect([10.0, 10.0], [50.0, 50.0]),
        strength: 4.0,
    }));
    let mut texture = DocumentTextureState::default();
    let effect_key = state.texture_key();
    let job = texture.start_job(effect_key);
    assert_eq!(
        texture.apply_result(job, effect_key, effect_key, test_color_image()),
        TextureApply::Applied
    );
    let (composite_frame, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(
        composite_frame.composite.is_some(),
        "the baked frame is painted while the blur exists"
    );

    // The effect job is still running when the blur goes away.
    let job = texture.start_job(effect_key);
    assert!(state.undo(), "the blur is removed");
    let plain_key = state.texture_key();
    let (plain, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(
        plain.composite.is_none(),
        "a plain document paints its live layers"
    );
    assert!(
        texture.committed().is_none(),
        "the committed composite handle is released"
    );
    assert!(
        texture.omission.is_none(),
        "the omission handle is released too"
    );
    assert!(
        texture.is_converting(),
        "a running conversion stays tracked until its reply arrives"
    );
    assert_eq!(
        texture.apply_result(job, effect_key, plain_key, test_color_image()),
        TextureApply::Restarted,
        "the old effect key is no longer the raster the window shows"
    );
    let (after, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(
        after.composite.is_none(),
        "the late effect reply leaves no composite behind"
    );
}

#[test]
fn test_plain_document_keeps_the_composite_until_its_layers_can_draw() {
    let ctx = egui::Context::default();
    let mut state = editor_state(100, 80);
    assert!(state.commit_annotation(Annotation::Blur {
        rect: rect([10.0, 10.0], [50.0, 50.0]),
        strength: 4.0,
    }));
    let mut texture = DocumentTextureState::default();
    let effect_key = state.texture_key();
    let job = texture.start_job(effect_key);
    assert_eq!(
        texture.apply_result(job, effect_key, effect_key, test_color_image()),
        TextureApply::Applied
    );
    // No in-frame budget: the layer texture has to come from a worker.
    let mut no_budget = 0;
    let (blurred, _) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture, &mut no_budget)
    });
    let composite = blurred.composite.expect("the baked frame is painted");

    assert!(state.undo(), "the blur is removed");
    let (waiting, _) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture, &mut no_budget)
    });
    assert!(
        waiting.layers.is_empty(),
        "the layer texture is still converting"
    );
    assert_eq!(
        waiting.composite,
        Some(composite),
        "the last baked frame stays until the layer can draw"
    );

    let (ready, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(
        ready.composite.is_none() && texture.committed().is_none(),
        "the composite is released once the layer texture exists"
    );
}

#[test]
fn test_layer_texture_conversions_share_one_frame_budget() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let base = state.document.layers()[0].id;
    let top = add_layer(&mut state, rect([10.0, 10.0], [30.0, 30.0]));
    let mut texture = DocumentTextureState::default();
    // The budget fits the base layer and leaves the top one to a worker.
    let mut sync_budget = 1_200;
    let (textures, _) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture, &mut sync_budget)
    });

    assert!(
        textures.layer_id(base).is_some(),
        "the first layer uses the frame budget"
    );
    assert!(
        textures.layer_id(top).is_none(),
        "the second layer waits for its worker"
    );
    let conversions = texture.take_layer_conversions();
    assert_eq!(conversions.len(), 1);
    assert_eq!(conversions[0].layer_id, top);
}

#[test]
fn test_oversized_layer_uploads_via_background_worker() {
    let ctx = egui::Context::default();
    let mut state = editor_state(3000, 3000);
    let id = state.document.layers()[0].id;
    let mut texture = DocumentTextureState::default();

    let (first, output) = sync_frame(&ctx, 1024, &mut state, &mut texture);
    assert!(
        first.layer_id(id).is_none(),
        "the layer waits for its worker"
    );
    let placeholder =
        uploaded_color_image(&output, first.placeholder).expect("the placeholder uploads");
    assert_eq!(placeholder.size, [1, 1]);
    assert_eq!(placeholder.pixels[0], egui::Color32::TRANSPARENT);

    let conversions = texture.take_layer_conversions();
    assert_eq!(conversions.len(), 1);
    assert_eq!(conversions[0].layer_id, id);
    assert_eq!(conversions[0].size, [1024, 1024]);

    let job = texture.start_layer(id).expect("the layer job starts");
    let ready = egui::ColorImage::from_rgba_unmultiplied([1024, 1024], &[0; 1024 * 1024 * 4]);
    assert!(texture.apply_layer(id, job, ready));
    let (second, output) = sync_frame(&ctx, 1024, &mut state, &mut texture);
    let uploaded = uploaded_color_image(&output, layer_texture(&second, id))
        .expect("the ready layer texture uploads");
    assert_eq!(uploaded.size, [1024, 1024]);
}

#[test]
fn test_scaled_layer_keeps_its_texture_and_converts_the_committed_raster_size() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let id = state.document.layers()[0].id;
    let mut texture = DocumentTextureState::default();

    let (first, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let first_texture = layer_texture(&first, id);

    state
        .document
        .apply(EditCommand::TransformLayer {
            id,
            rect: rect([0.0, 0.0], [20.0, 15.0]),
        })
        .expect("the layer shrinks");
    let (stale, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(
        stale.layer_id(id),
        Some(first_texture),
        "the old-size preview keeps painting until the fresh one arrives"
    );
    assert!(uploaded_color_image(&output, first_texture).is_none());
    let conversions = texture.take_layer_conversions();
    assert_eq!(conversions.len(), 1);
    assert_eq!(conversions[0].size, [20, 15]);

    let job = texture.start_layer(id).expect("the layer job starts");
    let ready = egui::ColorImage::from_rgba_unmultiplied([20, 15], &[0; 20 * 15 * 4]);
    assert!(texture.apply_layer(id, job, ready));
    let (fresh, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let uploaded = uploaded_color_image(&output, layer_texture(&fresh, id))
        .expect("the resampled preview uploads");
    assert_eq!(uploaded.size, [20, 15]);
}

#[test]
fn test_stale_ready_preview_does_not_replace_the_current_texture() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let id = state.document.layers()[0].id;
    let mut texture = DocumentTextureState::default();

    let (first, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let current = layer_texture(&first, id);

    state
        .document
        .apply(EditCommand::TransformLayer {
            id,
            rect: rect([0.0, 0.0], [20.0, 15.0]),
        })
        .expect("the layer shrinks");
    let _ = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let conversions = texture.take_layer_conversions();
    assert_eq!(conversions[0].size, [20, 15]);
    let job = texture.start_layer(id).expect("the job starts");

    assert!(state.undo(), "the resize is undone");
    let (restored, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(restored.layer_id(id), Some(current));

    let stale = egui::ColorImage::from_rgba_unmultiplied([20, 15], &[0; 20 * 15 * 4]);
    assert!(texture.apply_layer(id, job, stale));
    let (after, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(
        after.layer_id(id),
        Some(current),
        "the current texture stays after a stale preview arrives"
    );
    assert!(
        uploaded_color_image(&output, current).is_none(),
        "a stale preview is not uploaded over the current texture"
    );
    assert!(
        texture.take_layer_conversions().is_empty(),
        "the current texture needs no conversion"
    );
}

#[test]
fn test_undo_before_the_drain_requests_the_layer_texture_again() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let top = add_layer(&mut state, rect([0.0, 0.0], [3000.0, 3000.0]));
    let mut texture = DocumentTextureState::default();

    let _ = sync_frame(&ctx, 1024, &mut state, &mut texture);
    assert!(
        state.undo(),
        "the added layer is undone before its conversion drains"
    );
    let drained = texture.take_layer_conversions();
    assert!(
        drained.iter().any(|conversion| conversion.layer_id == top),
        "the undo drained the queued request without starting it"
    );

    assert!(state.redo(), "the layer comes back");
    let _ = sync_frame(&ctx, 1024, &mut state, &mut texture);
    assert!(
        texture
            .take_layer_conversions()
            .iter()
            .any(|conversion| conversion.layer_id == top),
        "the redone layer asks for its texture again"
    );
}

#[test]
fn test_scaled_layer_paints_the_matching_preview_and_falls_back_to_the_source() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let id = state.document.layers()[0].id;
    let mut texture = DocumentTextureState::default();

    state
        .document
        .apply(EditCommand::TransformLayer {
            id,
            rect: rect([0.0, 0.0], [20.0, 15.0]),
        })
        .expect("the layer shrinks");
    let (pending, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let source = layer_texture(&pending, id);
    assert_eq!(
        uploaded_color_image(&output, source)
            .expect("the source texture uploads")
            .size,
        [40, 30],
        "a pending preview paints the device-capped source texture"
    );
    let conversions = texture.take_layer_conversions();
    assert_eq!(
        conversions[0].size,
        [20, 15],
        "the scaled layer waits for its source before the preview"
    );
    let job = texture.start_layer(id).expect("the preview job starts");
    let ready = egui::ColorImage::from_rgba_unmultiplied([20, 15], &[0; 20 * 15 * 4]);
    assert!(texture.apply_layer(id, job, ready));
    let (matched, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let preview = layer_texture(&matched, id);
    assert_ne!(preview, source, "the matching preview gets its own texture");

    state.begin_layer_drag(
        id,
        crate::editor_state::LayerGrip::Corner(crate::editor_state::Corner::BottomRight),
        [20.0, 15.0],
    );
    state.mark_layer_drag_travelled();
    state.update_layer_drag([40.0, 30.0]);
    let (live, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(
        live.layer_id(id),
        Some(source),
        "a live transform paints the source texture"
    );

    state.cancel_layer_edit();
    assert!(state.undo(), "the shrink is undone");
    let (stale, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert_eq!(
        stale.layer_id(id),
        Some(source),
        "a stale-size preview paints the source texture"
    );
}

#[test]
fn test_layer_preview_size_resamples_to_the_committed_raster_size() {
    let native = image_layer([400, 200], rect([0.0, 0.0], [400.0, 200.0]));
    assert_eq!(
        layer_preview_size(&native, 2048),
        [400, 200],
        "a layer that fills its pixels keeps them"
    );

    let scaled_down = image_layer([400, 200], rect([0.0, 0.0], [200.0, 100.0]));
    assert_eq!(layer_preview_size(&scaled_down, 2048), [200, 100]);

    let scaled_up = image_layer([40, 30], rect([0.0, 0.0], [80.0, 60.0]));
    assert_eq!(layer_preview_size(&scaled_up, 2048), [80, 60]);

    let capped = image_layer([4000, 2000], rect([0.0, 0.0], [4000.0, 2000.0]));
    assert_eq!(
        layer_preview_size(&capped, 2048),
        [2048, 1024],
        "the device texture limit caps the preview"
    );

    let placed = image_layer([10, 10], rect([0.0, 0.0], [10.2, 10.0]));
    assert_eq!(
        layer_preview_size(&placed, 2048),
        [10, 10],
        "the preview covers the integer pixels export composites"
    );
    let moved = image_layer([10, 10], rect([0.4, 0.0], [10.6, 10.0]));
    assert_eq!(
        layer_preview_size(&moved, 2048),
        [11, 10],
        "a fractional move can change the pixel coverage, so it rebuilds"
    );
}

#[test]
fn test_hidden_layers_get_a_panel_thumbnail_when_the_panel_is_open() {
    let ctx = egui::Context::default();
    let mut state = editor_state(200, 100);
    let base = state.document.layers()[0].id;
    let top = add_layer(&mut state, rect([60.0, 10.0], [90.0, 40.0]));
    state
        .toggle_layer_visibility(base)
        .expect("the base layer hides");
    state.layers_panel_open = true;
    let mut texture = DocumentTextureState::default();

    let _ = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let conversions = texture.take_thumbnail_conversions();
    let hidden = conversions
        .iter()
        .find(|conversion| conversion.layer_id == base)
        .expect("a hidden layer still gets a thumbnail");
    let [width, height] = hidden.size;
    let pixels = &state
        .document
        .layer_by_id(base)
        .expect("the hidden layer stays in the document")
        .pixels;
    assert!(
        width <= pixels.width() && height <= pixels.height(),
        "the thumbnail never upscales the layer"
    );
    assert!(
        width.max(height) <= super::layers::LAYER_THUMBNAIL_SIDE,
        "the thumbnail stays within the panel thumbnail bound"
    );
    assert_eq!(
        u64::from(width) * u64::from(pixels.height()),
        u64::from(height) * u64::from(pixels.width()),
        "the thumbnail keeps the layer aspect"
    );
    assert!(
        conversions
            .iter()
            .any(|conversion| conversion.layer_id == top),
        "a visible layer gets one too"
    );

    let job = texture
        .start_thumbnail(base)
        .expect("the thumbnail job starts");
    let ready = egui::ColorImage::from_rgba_unmultiplied(
        [width as usize, height as usize],
        &vec![0; (width * height * 4) as usize],
    );
    assert!(texture.apply_thumbnail(base, job, ready));
    let (textures, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(
        textures.thumbnail_id(base).is_some(),
        "the hidden layer's thumbnail reaches the panel"
    );
}

/// One image layer with full-size pixels and a separate display rectangle.
fn image_layer(pixels: [u32; 2], rect: AnnotationRect) -> ImageLayer {
    ImageLayer {
        id: LayerId::next(),
        pixels: Arc::new(RgbaImage::new(pixels[0], pixels[1])),
        rect,
        visible: true,
        name: "Image".to_string(),
    }
}

#[test]
fn test_sync_document_texture_shows_a_placeholder_for_a_large_layer_first() {
    let ctx = egui::Context::default();
    let mut state = editor_state(3000, 3000);
    let mut texture = DocumentTextureState::default();

    let (textures, output) = sync_frame(&ctx, 4096, &mut state, &mut texture);
    assert!(textures.composite.is_none());
    assert_eq!(
        uploaded_color_image(&output, textures.placeholder)
            .expect("the placeholder uploads")
            .size,
        [1, 1]
    );
    assert_eq!(texture.requested_layers.len(), 1);
}

#[test]
fn test_sync_document_texture_uploads_a_ready_composite() {
    let ctx = egui::Context::default();
    let mut state = editor_state(2049, 1);
    assert!(state.commit_annotation(spotlight([0.0, 0.0], [10.0, 10.0])));
    let texture_key = state.texture_key();
    let ready = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 255, 0, 255]);
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(texture_key);
    assert_eq!(
        texture.apply_result(job_id, texture_key, texture_key, ready),
        TextureApply::Applied
    );

    let (textures, output) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    let composite = textures.composite.expect("the ready composite uploads");
    let uploaded = uploaded_color_image(&output, composite.id).expect("the composite is uploaded");
    assert_eq!(uploaded.size, [1, 1]);
    assert_eq!(
        uploaded.pixels[0],
        egui::Color32::from_rgba_unmultiplied(0, 255, 0, 255)
    );
    assert!(!texture.has_pending_job());
}

#[test]
fn test_sync_document_texture_omits_a_sole_effect_to_live_layers() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let spot = spotlight([2.0, 2.0], [20.0, 20.0]);
    assert!(state.commit_annotation(spot.clone()));
    state.selection = Some(SelectedItem::Annotation(0));
    state.begin_annotation_drag(crate::editor_state::Grip::Body, [5.0, 5.0]);
    state.mark_annotation_drag_travelled();
    assert_eq!(state.texture_key().omitted_effect, Some(0));
    let base = state.document.layers()[0].id;

    let mut texture = DocumentTextureState::default();
    let (textures, _) = sync_frame(&ctx, 2048, &mut state, &mut texture);
    assert!(
        textures.composite.is_none(),
        "the plain omission paints the cached layers instead of recomposing"
    );
    assert!(
        textures.layer_id(base).is_some(),
        "the layer texture stands in for the omitted effect"
    );
}

#[test]
fn test_texture_size_within_limit_keeps_images_that_fit() {
    assert_eq!(texture_size_within_limit([800, 600], 2048), [800, 600]);
    assert_eq!(texture_size_within_limit([2048, 1], 2048), [2048, 1]);
    assert_eq!(texture_size_within_limit([1, 2048], 2048), [1, 2048]);
    assert_eq!(texture_size_within_limit([1, 1], 2048), [1, 1]);
}

#[test]
fn test_texture_size_within_limit_scales_the_longest_side_to_the_limit() {
    assert_eq!(
        texture_size_within_limit([2049, 1], 2048),
        [2048, 1],
        "an image one pixel over the limit loses exactly one pixel"
    );
    assert_eq!(
        texture_size_within_limit([4096, 2048], 2048),
        [2048, 1024],
        "both sides keep the aspect ratio"
    );
    assert_eq!(
        texture_size_within_limit([10000, 1], 2048),
        [2048, 1],
        "a side that rounds to zero becomes one pixel"
    );
}

#[test]
fn test_document_texture_start_job_marks_converting() {
    let mut texture = DocumentTextureState::default();
    assert!(!texture.is_converting());

    let job_id = texture.start_job(key(3));

    assert!(texture.is_converting());
    assert!(matches!(
        &texture.job,
        TextureJob::Converting { id, key: converting } if *id == job_id && *converting == key(3)
    ));
}

#[test]
fn test_document_texture_apply_result_stores_a_ready_image() {
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(key(0));

    let outcome = texture.apply_result(job_id, key(0), key(0), test_color_image());

    assert_eq!(outcome, TextureApply::Applied);
    assert!(!texture.is_converting());
    assert!(texture.take_ready(key(0)).is_some());
    assert!(texture.take_ready(key(0)).is_none());
}

#[test]
fn test_document_texture_apply_result_restarts_a_stale_revision() {
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(key(0));

    let outcome = texture.apply_result(job_id, key(0), key(1), test_color_image());

    assert_eq!(outcome, TextureApply::Restarted);
    assert!(!texture.is_converting());
    assert!(texture.take_ready(key(1)).is_none());
}

#[test]
fn test_document_texture_apply_result_drops_a_foreign_job() {
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(key(0));
    let foreign = TextureJobId::next();
    assert_ne!(foreign, job_id);

    assert_eq!(
        texture.apply_result(foreign, key(0), key(0), test_color_image()),
        TextureApply::Dropped
    );
    assert!(texture.is_converting());
}

#[test]
fn test_document_texture_apply_result_drops_a_finished_job() {
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(key(0));
    assert_eq!(
        texture.apply_result(job_id, key(0), key(0), test_color_image()),
        TextureApply::Applied
    );

    assert_eq!(
        texture.apply_result(job_id, key(0), key(0), test_color_image()),
        TextureApply::Dropped,
        "a second result for a finished job is dropped"
    );
}

#[test]
fn test_document_texture_take_ready_drops_a_stale_image() {
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(key(0));
    assert_eq!(
        texture.apply_result(job_id, key(0), key(0), test_color_image()),
        TextureApply::Applied
    );

    assert!(texture.take_ready(key(1)).is_none());
    assert!(
        !texture.has_pending_job(),
        "a stale ready image does not block the next conversion"
    );
}

#[test]
fn test_document_texture_take_ready_keeps_a_running_job() {
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(key(0));

    assert!(texture.take_ready(key(1)).is_none());
    assert!(texture.is_converting());
    assert_eq!(
        texture.apply_result(job_id, key(0), key(0), test_color_image()),
        TextureApply::Applied
    );
}

#[test]
fn test_texture_apply_needs_redraw_for_applied_and_restarted() {
    assert!(TextureApply::Applied.needs_redraw());
    assert!(TextureApply::Restarted.needs_redraw());
    assert!(!TextureApply::Dropped.needs_redraw());
}

#[test]
fn test_texture_conversion_requests_only_composite_documents() {
    let plain = editor_state(3000, 3000);
    let texture = DocumentTextureState::default();
    assert_eq!(
        texture.conversion(&plain, 4096),
        None,
        "a plain document paints cached layer textures"
    );

    let mut effect = editor_state(3000, 3000);
    assert!(effect.commit_annotation(spotlight([2.0, 2.0], [20.0, 20.0])));
    let mut texture = DocumentTextureState::default();
    let conversion = texture
        .conversion(&effect, 4096)
        .expect("a large composite starts a worker");
    assert_eq!(conversion.key, effect.texture_key());
    texture.start_job(conversion.key);
    assert_eq!(
        texture.conversion(&effect, 4096),
        None,
        "a running worker holds the revision"
    );
}

#[test]
fn test_apply_document_texture_drops_a_closed_window() {
    let mut host = WindowHost::new(UploadDestination::Sftp);

    assert_eq!(
        host.apply_document_texture(
            WindowId::dummy(),
            TextureJobId::next(),
            key(0),
            test_color_image()
        ),
        TextureApply::Dropped,
        "a texture for a closed window is dropped"
    );
}

#[test]
fn test_texture_source_filters_vector_ink_and_the_omitted_effect() {
    let mut document = ImageDocument::new(RgbaImage::from_pixel(60, 40, Rgba([9, 8, 7, 255])));
    document
        .apply(EditCommand::AddAnnotation(Annotation::Blur {
            rect: rect([2.0, 2.0], [20.0, 20.0]),
            strength: 4.0,
        }))
        .expect("the blur is added");
    document
        .apply(EditCommand::AddAnnotation(Annotation::Arrow {
            start: [5.0, 5.0],
            end: [40.0, 30.0],
            color: [255, 0, 0, 255],
            stroke_width: 4.0,
        }))
        .expect("the arrow is added");
    document
        .apply(EditCommand::AddAnnotation(spotlight(
            [10.0, 10.0],
            [50.0, 35.0],
        )))
        .expect("the spotlight is added");

    let source = texture_source_for(&document, key(1));
    assert_eq!(source.effects.len(), 2, "only effects reach the worker");
    assert!(matches!(source.effects[0], Annotation::Blur { .. }));
    assert!(matches!(source.effects[1], Annotation::Spotlight { .. }));

    let omitted = texture_source_for(
        &document,
        TextureKey {
            revision: 1,
            omitted_effect: Some(0),
        },
    );
    assert_eq!(omitted.effects.len(), 1);
    assert!(matches!(omitted.effects[0], Annotation::Spotlight { .. }));
}

#[test]
fn test_window_content_exposes_editor_document_only_for_editor_windows() {
    let editor = WindowContent::Editor(Box::new(editor_state(40, 30)));
    let document = document_for_content(&editor).expect("an editor window holds a document");
    assert_eq!([document.width(), document.height()], [40, 30]);

    let preferences = WindowContent::Preferences(Box::new(prefs_state()));
    assert!(document_for_content(&preferences).is_none());

    let prompt = WindowContent::HostKeyPrompt(host_key_prompt());
    assert!(document_for_content(&prompt).is_none());

    let onboarding = WindowContent::Onboarding(onboarding_window_state());
    assert!(document_for_content(&onboarding).is_none());
}
