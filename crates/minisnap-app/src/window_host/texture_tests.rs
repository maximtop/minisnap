use image::{Rgba, RgbaImage};
use minisnap_core::config::UploadDestination;
use minisnap_core::document::{Annotation, AnnotationRect, EditCommand};

use super::super::test_helpers::{
    editor_state, host_key_prompt, onboarding_window_state, prefs_state,
};
use super::*;
use crate::editor_state::{ActiveDraft, CropDraft, Grip};

#[test]
fn test_sync_document_texture_skips_an_annotation_undo() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let mut texture = DocumentTextureState::default();

    let (first, _) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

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
    assert_eq!(
        state.texture_key().revision,
        0,
        "undoing an annotation must keep the uploaded revision"
    );

    let (second, output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(second, first, "the frame keeps the uploaded texture");
    assert!(
        uploaded_color_image(&output, second).is_none(),
        "undoing an annotation must need no upload"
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

#[test]
fn test_sync_document_texture_uploads_on_first_frame_and_reuses_the_handle() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let mut texture = DocumentTextureState::default();

    let (first, first_output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    let uploaded =
        uploaded_color_image(&first_output, first).expect("the first frame uploads the document");
    assert_eq!(uploaded.size, [40, 30]);

    let (second, second_output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(second, first, "an unchanged frame keeps the texture id");
    assert!(
        uploaded_color_image(&second_output, second).is_none(),
        "an unchanged frame must upload nothing"
    );
    assert!(matches!(
        texture.texture,
        DocumentTexture::Uploaded { key: uploaded, .. } if uploaded == state.texture_key()
    ));
}

#[test]
fn test_frame_resyncs_a_document_grown_while_drawing() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let mut texture = DocumentTextureState::default();

    let (first, _) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    let (id, output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        let painted = sync_document_texture(ctx, &mut state, &mut texture);
        assert!(
            state.commit_annotation(Annotation::Text {
                position: [30.0, 10.0],
                content: "HHHH".to_string(),
                color: [0, 0, 0, 255],
                font_size: 40.0,
                rotation_radians: 0.0,
            }),
            "the annotation grows the document while the pass draws"
        );
        let after = sync_document_texture(ctx, &mut state, &mut texture);
        assert_eq!(
            after, painted,
            "the post-draw sync keeps the id the pass painted"
        );
        painted
    });

    assert_eq!(id, first, "the pass reuses the uploaded handle");
    assert!(state.document.width() > 40, "the document grew");
    let uploaded = uploaded_color_image(&output, id).expect("the pass uploads the grown document");
    assert_eq!(
        uploaded.size,
        [
            state.document.width() as usize,
            state.document.height() as usize
        ],
        "the texture uploaded for the painted id has the new document size"
    );
}

#[test]
fn test_sync_document_texture_sets_the_cropped_pixels_on_the_same_handle() {
    let ctx = egui::Context::default();
    let image = RgbaImage::from_fn(40, 30, |x, y| Rgba([x as u8, y as u8, 7, 255]));
    let mut state = EditorState::new(ImageDocument::new(image), Default::default());
    let mut texture = DocumentTextureState::default();

    let (first, _) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [3.0, 2.0],
            current: [13.0, 12.0],
        },
        drag: None,
    });
    state.confirm_crop().expect("the crop succeeds");
    assert_eq!(state.texture_key().revision, 1);

    let (second, second_output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(second, first, "a new revision reuses the uploaded handle");
    let uploaded = uploaded_color_image(&second_output, second)
        .expect("the cropped frame uploads the document");
    assert_eq!(
        uploaded.size,
        [10, 10],
        "the upload carries the cropped pixels"
    );
    assert_eq!(
        uploaded.pixels[0],
        egui::Color32::from_rgba_unmultiplied(3, 2, 7, 255),
        "the first uploaded pixel must be the source pixel at the crop origin"
    );
    assert_eq!(
        uploaded.pixels[9 * 10 + 9],
        egui::Color32::from_rgba_unmultiplied(12, 11, 7, 255),
        "the last uploaded pixel must be the source pixel at the crop corner"
    );
    assert!(matches!(
        texture.texture,
        DocumentTexture::Uploaded { key: uploaded, .. } if uploaded == key(1)
    ));
}

#[test]
fn test_convert_synchronously_at_or_below_the_pixel_threshold() {
    assert!(
        convert_synchronously([4000, 2000], [4000, 2000]),
        "exactly 8 MP still converts in the frame"
    );
    assert!(
        !convert_synchronously([4001, 2000], [4001, 2000]),
        "a document above 8 MP waits for a worker"
    );
    assert!(
        !convert_synchronously([100, 100], [50, 50]),
        "a downscaled preview always goes to a worker"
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
    assert!(
        texture.take_ready(key(0)).is_some(),
        "the current ready image is taken"
    );
    assert!(
        texture.take_ready(key(0)).is_none(),
        "ready pixels are consumed once"
    );
}

#[test]
fn test_document_texture_apply_result_restarts_a_stale_revision() {
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(key(0));

    let outcome = texture.apply_result(job_id, key(0), key(1), test_color_image());

    assert_eq!(outcome, TextureApply::Restarted);
    assert!(
        !texture.is_converting(),
        "the finished job leaves no current conversion"
    );
    assert!(texture.take_ready(key(1)).is_none());
}

#[test]
fn test_document_texture_apply_result_drops_a_foreign_job() {
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(key(0));
    let foreign = TextureJobId::next();
    assert_ne!(foreign, job_id);

    let outcome = texture.apply_result(foreign, key(0), key(0), test_color_image());

    assert_eq!(outcome, TextureApply::Dropped);
    assert!(
        texture.is_converting(),
        "a foreign result leaves the job running"
    );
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
fn test_document_texture_drops_a_result_for_a_reused_window() {
    let mut old = DocumentTextureState::default();
    let old_job = old.start_job(key(0));
    let mut new = DocumentTextureState::default();
    let new_job = new.start_job(key(0));
    assert_ne!(old_job, new_job);

    assert_eq!(
        new.apply_result(old_job, key(0), key(0), test_color_image()),
        TextureApply::Dropped,
        "the reused window drops the old window's result"
    );
    assert_eq!(
        new.apply_result(new_job, key(0), key(0), test_color_image()),
        TextureApply::Applied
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

    assert!(
        texture.take_ready(key(1)).is_none(),
        "an image for another revision is dropped"
    );
    assert!(
        !texture.has_pending_job(),
        "a stale ready image does not block the next conversion"
    );
}

#[test]
fn test_texture_conversion_skips_a_small_revision() {
    let state = editor_state(40, 30);
    let texture = DocumentTextureState::default();

    assert_eq!(
        texture.conversion(&state, 4096),
        None,
        "a small revision converts in the next frame, not on a worker"
    );
}

#[test]
fn test_texture_conversion_requests_a_large_revision_once() {
    let state = editor_state(3000, 3000);
    let mut texture = DocumentTextureState::default();

    assert_eq!(
        texture.conversion(&state, 4096),
        Some(TextureConversion {
            key: key(0),
            preview: [3000, 3000],
            max_side: 4096,
        }),
        "a large revision starts a worker"
    );
    texture.start_job(key(0));
    assert_eq!(
        texture.conversion(&state, 4096),
        None,
        "a running worker holds the revision"
    );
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

#[test]
fn test_sync_document_texture_keeps_the_previous_texture_while_a_job_runs() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let mut texture = DocumentTextureState::default();

    let (first, _) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    state.document.base_image = RgbaImage::from_pixel(3000, 3000, Rgba([1, 2, 3, 255]));
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [0.0, 0.0],
            current: [3000.0, 3000.0],
        },
        drag: None,
    });
    state.confirm_crop().expect("the full-image crop succeeds");
    assert_eq!(state.texture_key().revision, 1);
    texture.start_job(key(1));
    assert!(texture.is_converting());

    let (second, output) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(
        second, first,
        "an in-flight revision keeps the uploaded texture"
    );
    assert!(
        uploaded_color_image(&output, second).is_none(),
        "the in-flight revision does not convert in the frame"
    );
    assert!(texture.committed_id().is_some());
    assert!(texture.is_converting(), "the job stays in flight");
}

#[test]
fn test_document_texture_needs_no_conversion_for_the_uploaded_revision() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let mut texture = DocumentTextureState::default();
    crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    assert!(
        !texture.needs_conversion(state.texture_key()),
        "the uploaded revision needs no conversion"
    );
}

#[test]
fn test_document_texture_take_ready_keeps_a_running_job() {
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(key(0));

    assert!(texture.take_ready(key(1)).is_none());

    assert!(
        texture.is_converting(),
        "a running job survives an unrelated frame"
    );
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
fn test_sync_document_texture_uploads_a_ready_texture() {
    let ctx = egui::Context::default();
    // A document over the texture limit always goes to a worker.
    let mut state = editor_state(2049, 1);
    let texture_key = state.texture_key();
    let ready = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 255, 0, 255]);
    let mut texture = DocumentTextureState::default();
    let job_id = texture.start_job(texture_key);
    assert_eq!(
        texture.apply_result(job_id, texture_key, texture_key, ready),
        TextureApply::Applied
    );

    let (id, output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    let uploaded = uploaded_color_image(&output, id).expect("the ready texture is uploaded");
    assert_eq!(uploaded.size, [1, 1]);
    assert_eq!(
        uploaded.pixels[0],
        egui::Color32::from_rgba_unmultiplied(0, 255, 0, 255),
        "the frame uploads the ready image instead of converting the document"
    );
    assert!(texture.committed_id().is_some());
    assert!(
        !texture.has_pending_job(),
        "the upload finishes the conversion"
    );
}

#[test]
fn test_sync_document_texture_shows_a_placeholder_first_for_a_large_window() {
    let ctx = egui::Context::default();
    let mut state = editor_state(3000, 3000);
    let mut texture = DocumentTextureState::default();

    let (id, output) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    let placeholder =
        uploaded_color_image(&output, id).expect("the first frame uploads the placeholder");
    assert_eq!(
        placeholder.size,
        [1, 1],
        "a large document starts with a 1x1 placeholder"
    );
    assert_eq!(
        placeholder.pixels[0],
        egui::Color32::TRANSPARENT,
        "the placeholder is transparent"
    );
    assert!(texture.placeholder.is_some());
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
fn test_window_content_exposes_editor_document_only_for_editor_windows() {
    let editor = WindowContent::Editor(Box::new(editor_state(40, 30)));
    let document = document_for_content(&editor).expect("an editor window holds a document");
    assert_eq!(document.base_image.dimensions(), (40, 30));

    let preferences = WindowContent::Preferences(Box::new(prefs_state()));
    assert!(
        document_for_content(&preferences).is_none(),
        "the preferences window holds no document"
    );

    let prompt = WindowContent::HostKeyPrompt(host_key_prompt());
    assert!(
        document_for_content(&prompt).is_none(),
        "the host key prompt holds no document"
    );

    let onboarding = WindowContent::Onboarding(onboarding_window_state());
    assert!(
        document_for_content(&onboarding).is_none(),
        "the onboarding window holds no document"
    );
}

fn texture_rect(min: [f32; 2], max: [f32; 2]) -> AnnotationRect {
    AnnotationRect::from_corners(min, max).expect("the test corners are finite")
}

fn texture_spotlight(min: [f32; 2], max: [f32; 2]) -> Annotation {
    Annotation::Spotlight {
        rect: texture_rect(min, max),
    }
}

#[test]
fn test_texture_source_filters_vector_ink_and_the_omitted_effect() {
    let mut document = ImageDocument::new(RgbaImage::from_pixel(60, 40, Rgba([9, 8, 7, 255])));
    document
        .apply(EditCommand::AddAnnotation(Annotation::Blur {
            rect: texture_rect([2.0, 2.0], [20.0, 20.0]),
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
        .apply(EditCommand::AddAnnotation(texture_spotlight(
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
fn test_sync_document_texture_omits_a_dragged_effect_and_restores_on_cancel() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let mut texture = DocumentTextureState::default();

    let (first, _) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(texture.handle_for(key(0)), Some(first));
    let spotlight = texture_spotlight([2.0, 2.0], [20.0, 20.0]);
    assert!(
        state.commit_annotation(spotlight.clone()),
        "the spotlight is committed"
    );
    let committed_key = state.texture_key();
    assert_eq!(committed_key.revision, 1);

    let job = texture.start_job(committed_key);
    let green = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 255, 0, 255]);
    assert_eq!(
        texture.apply_result(job, committed_key, committed_key, green),
        TextureApply::Applied
    );
    let (committed, _) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(
        texture.handle_for(committed_key),
        Some(committed),
        "the committed effect uploads its own pixels"
    );

    state.active_draft = Some(ActiveDraft::AnnotationDrag {
        index: 0,
        original: spotlight.clone(),
        preview: spotlight,
        grip: Grip::Body,
        anchor: [5.0, 5.0],
        travelled: true,
    });
    let omitted_key = state.texture_key();
    assert_eq!(omitted_key.omitted_effect, Some(0));

    let (omitted, output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    let uploaded = uploaded_color_image(&output, omitted)
        .expect("the plain omission source converts in the frame");
    assert_eq!(
        uploaded.size,
        [40, 30],
        "the omission raster is the base image"
    );
    assert_eq!(
        uploaded.pixels[0],
        egui::Color32::from_rgba_unmultiplied(5, 10, 15, 255),
        "without its only effect the raster is the plain screenshot"
    );

    state.active_draft = None;
    let (restored, output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(
        restored, committed,
        "cancelling restores the committed handle"
    );
    assert!(uploaded_color_image(&output, restored).is_none());
}

#[test]
fn test_sync_document_texture_keeps_the_committed_texture_while_an_omission_converts() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let mut texture = DocumentTextureState::default();
    let first_spotlight = texture_spotlight([2.0, 2.0], [20.0, 20.0]);
    let second_spotlight = texture_spotlight([10.0, 5.0], [30.0, 25.0]);
    assert!(state.commit_annotation(first_spotlight.clone()));
    assert!(state.commit_annotation(second_spotlight));
    let committed_key = state.texture_key();

    let job = texture.start_job(committed_key);
    let green = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 255, 0, 255]);
    texture.apply_result(job, committed_key, committed_key, green);
    let (committed, _) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    state.active_draft = Some(ActiveDraft::AnnotationDrag {
        index: 0,
        original: first_spotlight.clone(),
        preview: first_spotlight,
        grip: Grip::Body,
        anchor: [5.0, 5.0],
        travelled: true,
    });
    let omitted_key = state.texture_key();

    let (pending, output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(
        pending, committed,
        "the pending omission keeps the committed texture instead of blanking"
    );
    assert!(
        uploaded_color_image(&output, pending).is_none(),
        "the committed texture is reused without an upload"
    );

    let job = texture.start_job(omitted_key);
    let omission_image = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[9, 8, 7, 255]);
    texture.apply_result(job, omitted_key, omitted_key, omission_image);
    let (omission, output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_ne!(omission, committed);
    assert_eq!(
        uploaded_color_image(&output, omission)
            .expect("the ready omission uploads")
            .size,
        [1, 1]
    );
    let (again, output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(again, omission, "the omission handle is reused");
    assert!(uploaded_color_image(&output, again).is_none());

    state.active_draft = None;
    let (restored, output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(
        restored, committed,
        "cancelling restores the committed handle"
    );
    assert!(uploaded_color_image(&output, restored).is_none());
}

#[test]
fn test_sync_document_texture_shows_the_placeholder_before_any_committed_texture() {
    let ctx = egui::Context::default();
    let mut state = editor_state(40, 30);
    let mut texture = DocumentTextureState::default();
    let first_spotlight = texture_spotlight([2.0, 2.0], [20.0, 20.0]);
    assert!(state.commit_annotation(first_spotlight.clone()));
    assert!(state.commit_annotation(texture_spotlight([10.0, 5.0], [30.0, 25.0])));
    state.active_draft = Some(ActiveDraft::AnnotationDrag {
        index: 0,
        original: first_spotlight.clone(),
        preview: first_spotlight,
        grip: Grip::Body,
        anchor: [5.0, 5.0],
        travelled: true,
    });

    let (placeholder, output) = crate::test_support::frame_output(&ctx, 2048, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    let image = uploaded_color_image(&output, placeholder)
        .expect("a window with no committed texture uploads the placeholder");
    assert_eq!(image.size, [1, 1]);
    assert_eq!(image.pixels[0], egui::Color32::TRANSPARENT);
}

#[test]
fn test_texture_conversion_requests_the_key_with_the_omitted_effect() {
    let mut state = editor_state(3000, 3000);
    let spotlight = texture_spotlight([2.0, 2.0], [20.0, 20.0]);
    assert!(state.commit_annotation(spotlight.clone()));
    state.active_draft = Some(ActiveDraft::AnnotationDrag {
        index: 0,
        original: spotlight.clone(),
        preview: spotlight,
        grip: Grip::Body,
        anchor: [5.0, 5.0],
        travelled: true,
    });
    let mut texture = DocumentTextureState::default();
    let conversion = texture
        .conversion(&state, 4096)
        .expect("a large omission starts a worker");
    assert_eq!(conversion.key, state.texture_key());
    assert_eq!(conversion.key.omitted_effect, Some(0));
    texture.start_job(conversion.key);
    assert_eq!(
        texture.conversion(&state, 4096),
        None,
        "pointer motion reuses the running omission job"
    );
}

#[test]
fn test_released_effect_shows_its_omission_raster_until_the_new_raster_arrives() {
    let ctx = egui::Context::default();
    let mut state = editor_state(3000, 3000);
    let spotlight = texture_spotlight([2.0, 2.0], [20.0, 20.0]);
    assert!(state.commit_annotation(spotlight.clone()));
    let committed_key = state.texture_key();
    let mut texture = DocumentTextureState::default();

    let ready = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 255, 0, 255]);
    let job = texture.start_job(committed_key);
    texture.apply_result(job, committed_key, committed_key, ready.clone());
    let (committed, _) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    state.selection = Some(0);
    state.begin_annotation_drag(Grip::Body, [5.0, 5.0]);
    state.mark_annotation_drag_travelled();
    let drag_key = state.texture_key();
    assert_eq!(drag_key.omitted_effect, Some(0));
    let job = texture.start_job(drag_key);
    texture.apply_result(job, drag_key, drag_key, ready.clone());
    let (omission, _) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_ne!(omission, committed);

    state.update_annotation_drag([12.0, 9.0], false);
    state
        .finish_annotation_edit()
        .expect("the moved spotlight commits");
    assert_eq!(state.pending_effect(), Some(0));
    assert!(
        state.is_pending_effect(0),
        "the outline stays at the new spot"
    );

    let (shown, output) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(
        shown, omission,
        "after release the omission raster is shown, not the old effect position"
    );
    assert!(
        uploaded_color_image(&output, shown).is_none(),
        "the omission handle is reused without another upload"
    );

    let new_key = state.texture_key();
    assert_eq!(new_key.omitted_effect, None);
    let job = texture.start_job(new_key);
    texture.apply_result(job, new_key, new_key, ready);
    let (new_handle, _) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_ne!(new_handle, omission);
    assert_eq!(
        state.pending_effect(),
        None,
        "the uploaded raster ends the pending outline"
    );
    assert!(
        texture.omission.is_none(),
        "the obsolete omission texels are released"
    );
}

#[test]
fn test_released_effect_without_an_omission_keeps_the_committed_texture() {
    let ctx = egui::Context::default();
    let mut state = editor_state(3000, 3000);
    let spotlight = texture_spotlight([2.0, 2.0], [20.0, 20.0]);
    assert!(state.commit_annotation(spotlight.clone()));
    let committed_key = state.texture_key();
    let mut texture = DocumentTextureState::default();

    let ready = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 255, 0, 255]);
    let job = texture.start_job(committed_key);
    texture.apply_result(job, committed_key, committed_key, ready);
    let (committed, _) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    state.selection = Some(0);
    state.begin_annotation_drag(Grip::Body, [5.0, 5.0]);
    state.mark_annotation_drag_travelled();
    state.update_annotation_drag([12.0, 9.0], false);
    state
        .finish_annotation_edit()
        .expect("the moved spotlight commits");

    let (shown, output) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(
        shown, committed,
        "without an omission raster the committed texture stays until the new one arrives"
    );
    assert!(
        uploaded_color_image(&output, shown).is_none(),
        "the committed handle is reused without a placeholder upload"
    );
}

#[test]
fn test_undo_of_a_blur_move_keeps_the_committed_handle() {
    let ctx = egui::Context::default();
    let mut state = editor_state(3000, 3000);
    assert!(state.commit_annotation(Annotation::Blur {
        rect: texture_rect([2.0, 2.0], [20.0, 20.0]),
        strength: 12.0,
    }));
    let committed_key = state.texture_key();
    let mut texture = DocumentTextureState::default();

    let ready = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 255, 0, 255]);
    let job = texture.start_job(committed_key);
    texture.apply_result(job, committed_key, committed_key, ready);
    let (committed, _) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    state.selection = Some(0);
    state.begin_annotation_drag(Grip::Body, [5.0, 5.0]);
    state.mark_annotation_drag_travelled();
    state.update_annotation_drag([12.0, 9.0], false);
    state
        .finish_annotation_edit()
        .expect("the blur move commits");
    assert!(state.undo(), "the move is undone");

    let (shown, output) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(
        shown, committed,
        "undo keeps the committed texture, not the placeholder"
    );
    assert!(
        uploaded_color_image(&output, shown).is_none(),
        "undo uploads nothing in the frame"
    );
}

#[test]
fn test_undo_of_ink_keeps_the_pending_omission_raster() {
    let ctx = egui::Context::default();
    let mut state = editor_state(3000, 3000);
    let spotlight = texture_spotlight([2.0, 2.0], [20.0, 20.0]);
    assert!(state.commit_annotation(spotlight.clone()));
    let committed_key = state.texture_key();
    let mut texture = DocumentTextureState::default();

    let ready = egui::ColorImage::from_rgba_unmultiplied([1, 1], &[0, 255, 0, 255]);
    let job = texture.start_job(committed_key);
    texture.apply_result(job, committed_key, committed_key, ready.clone());
    let (_committed, _) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    state.selection = Some(0);
    state.begin_annotation_drag(Grip::Body, [5.0, 5.0]);
    state.mark_annotation_drag_travelled();
    let drag_key = state.texture_key();
    let job = texture.start_job(drag_key);
    texture.apply_result(job, drag_key, drag_key, ready);
    let (omission, _) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });

    state.update_annotation_drag([12.0, 9.0], false);
    state.finish_annotation_edit().expect("the move commits");
    assert!(state.commit_annotation(Annotation::Arrow {
        start: [100.0, 100.0],
        end: [200.0, 100.0],
        color: [0, 0, 0, 255],
        stroke_width: 4.0,
    }));
    assert!(state.undo(), "the ink add is undone");

    let (shown, output) = crate::test_support::frame_output(&ctx, 4096, |ctx| {
        sync_document_texture(ctx, &mut state, &mut texture)
    });
    assert_eq!(
        shown, omission,
        "an ink-only undo keeps the moved effect's omission raster"
    );
    assert!(uploaded_color_image(&output, shown).is_none());
}
