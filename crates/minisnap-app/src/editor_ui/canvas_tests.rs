use super::*;

use egui::{Color32, Pos2, Rect, Shape, Vec2};
use minisnap_core::config::UploadDestination;
use minisnap_core::document::{Annotation, EditCommand};

use crate::document_texture::{CompositeTexture, EditorTextures};
use crate::editor_state::ViewportTransform;

use super::super::draw_editor_ui;
use super::super::fonts::configure_egui_fonts;
use super::super::test_helpers::{
    draw_editor_frame, editor_context, flatten_shapes, run_frame, test_state, text_shapes,
};

#[test]
fn test_annotations_are_clipped_to_the_image_rectangle() {
    let ctx = egui::Context::default();
    configure_egui_fonts(&ctx);
    crate::icons::install(&ctx).expect("the embedded icon masks install");
    let mut state = test_state(100, 100);
    state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Arrow {
            start: [10.0, 10.0],
            end: [80.0, 70.0],
            color: [255, 0, 0, 255],
            stroke_width: 4.0,
        }))
        .expect("the annotation is added");

    let clips = crate::test_support::frame_vector_clip_rects(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_ui(
            ctx,
            &mut state,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            2.0,
            UploadDestination::Sftp,
        );
    });
    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let transform = ViewportTransform::new(
        [canvas.min.x, canvas.min.y],
        [canvas.width(), canvas.height()],
        [100, 100],
        state.zoom,
        state.pan,
        2.0,
    );
    let size = transform.logical_image_size();
    let expected = Rect::from_min_size(
        Pos2::new(transform.origin[0], transform.origin[1]),
        Vec2::new(size[0], size[1]),
    );

    let inside_canvas: Vec<Rect> = clips
        .into_iter()
        .filter(|clip| canvas.contains_rect(*clip))
        .collect();
    assert!(
        !inside_canvas.is_empty(),
        "the arrow must be painted: {canvas:?}"
    );
    assert!(
        inside_canvas.iter().all(|clip| {
            (clip.min - expected.min).length() < 0.5 && (clip.max - expected.max).length() < 0.5
        }),
        "every annotation must be clipped to the image rectangle {expected:?}: {inside_canvas:?}"
    );
}

#[test]
fn test_checkerboard_is_clipped_to_the_canvas_and_painted_before_the_texture() {
    let ctx = editor_context();
    let mut state = test_state(2000, 1500);

    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(900.0, 700.0),
        )),
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        let _ = draw_editor_frame(ctx, &mut state);
    });
    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let tokens = crate::theme::tokens(&ctx);
    let checker_image = checker_image(tokens);
    assert_eq!(checker_image.pixels.len(), 4);
    assert_eq!(checker_image.pixels[0], tokens.checker_light);
    assert_eq!(checker_image.pixels[1], tokens.checker_dark);
    assert_ne!(
        checker_image.pixels[0], checker_image.pixels[1],
        "the checker texture must hold both colours"
    );
    assert_eq!(checker_image.pixels[0], checker_image.pixels[3]);

    let checker_id = checker_texture(&ctx, tokens).id();
    let mut checker = None;
    for clipped in &output.shapes {
        if let Shape::Mesh(mesh) = &clipped.shape
            && mesh.texture_id == checker_id
            && checker.is_none()
        {
            checker = Some(clipped);
        }
    }

    let checker = checker.expect("the checker texture must be painted");
    let mesh = match &checker.shape {
        Shape::Mesh(mesh) => mesh,
        other => panic!("the checkerboard must be one mesh, got {other:?}"),
    };
    assert_eq!(
        mesh.vertices.len(),
        4,
        "the checkerboard must cost one quad per frame"
    );
    assert!(
        canvas.expand(0.5).contains_rect(checker.clip_rect),
        "the checkerboard clip {:?} must stay inside the canvas {canvas:?}",
        checker.clip_rect
    );

    let image_index = output
        .shapes
        .iter()
        .position(|clipped| {
            matches!(
                &clipped.shape,
                Shape::Mesh(mesh)
                    if mesh.texture_id == egui::TextureId::Managed(0) && mesh.vertices.len() == 4
            )
        })
        .expect("the image texture must be painted");
    let checker_index = output
        .shapes
        .iter()
        .position(
            |clipped| matches!(&clipped.shape, Shape::Mesh(mesh) if mesh.texture_id == checker_id),
        )
        .expect("the checker texture must be painted");
    assert!(
        checker_index < image_index,
        "the checkerboard must be painted before the image texture"
    );
}

#[test]
fn test_grown_text_preview_is_not_clipped_at_the_right_edge() {
    let ctx = editor_context();
    ctx.set_pixels_per_point(1.0);
    let mut state = test_state(200, 150);
    assert!(state.commit_annotation(Annotation::Text {
        position: [190.0, 20.0],
        content: "H".to_string(),
        color: [0, 0, 0, 255],
        font_size: 48.0,
        rotation_radians: 0.0,
    }));

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_ui(
            ctx,
            &mut state,
            &EditorTextures::placeholder(egui::TextureId::Managed(0)),
            1.0,
            UploadDestination::Sftp,
        );
    });
    let canvas =
        crate::test_support::widget_rect("canvas").expect("the canvas rectangle is recorded");
    let transform = ViewportTransform::new(
        [canvas.min.x, canvas.min.y],
        [canvas.width(), canvas.height()],
        [state.document.width(), state.document.height()],
        state.zoom,
        state.pan,
        1.0,
    );
    let image_right = transform.image_to_screen([state.document.width() as f32, 0.0])[0];
    let ink_color = Color32::from_rgba_unmultiplied(0, 0, 0, 255);
    let text = text_shapes(shapes)
        .into_iter()
        .find(|text| text.override_text_color == Some(ink_color))
        .expect("the ink galley is painted");

    assert!(
        text.pos.x + text.galley.size().x <= image_right + 1.0,
        "the grown preview text ends at {}, past the image right edge {image_right}",
        text.pos.x + text.galley.size().x
    );
}

#[test]
fn test_composite_from_another_canvas_size_falls_back_to_the_layers() {
    let ctx = editor_context();
    let mut state = test_state(100, 80);
    let layer = state.document.layers()[0].id;
    let composite = egui::TextureId::Managed(1_001);
    let layer_texture = egui::TextureId::Managed(1_002);
    let textures = EditorTextures {
        composite: Some(CompositeTexture {
            id: composite,
            canvas_size: [90, 80],
        }),
        layers: std::collections::HashMap::from([(layer, layer_texture)]),
        thumbnails: std::collections::HashMap::new(),
        placeholder: egui::TextureId::Managed(1_003),
    };

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_ui(ctx, &mut state, &textures, 2.0, UploadDestination::Sftp);
    });
    let mut flat = Vec::new();
    flatten_shapes(&shapes, &mut flat);
    let painted: Vec<egui::TextureId> = flat
        .iter()
        .filter_map(|shape| match shape {
            Shape::Mesh(mesh) => Some(mesh.texture_id),
            _ => None,
        })
        .collect();

    assert!(
        !painted.contains(&composite),
        "an old composite is not stretched over a new canvas"
    );
    assert!(
        painted.contains(&layer_texture),
        "the live layer textures stand in for it"
    );
}

#[test]
fn test_old_composite_stays_until_every_visible_layer_has_a_texture() {
    let ctx = editor_context();
    let mut state = test_state(100, 80);
    let composite = egui::TextureId::Managed(1_001);
    let placeholder = egui::TextureId::Managed(1_003);
    let textures = EditorTextures {
        composite: Some(CompositeTexture {
            id: composite,
            canvas_size: [90, 80],
        }),
        layers: std::collections::HashMap::new(),
        thumbnails: std::collections::HashMap::new(),
        placeholder,
    };

    let shapes = crate::test_support::frame_shapes(&ctx, Vec::new(), |ctx| {
        let _ = draw_editor_ui(ctx, &mut state, &textures, 2.0, UploadDestination::Sftp);
    });
    let mut flat = Vec::new();
    flatten_shapes(&shapes, &mut flat);
    let painted: Vec<egui::TextureId> = flat
        .iter()
        .filter_map(|shape| match shape {
            Shape::Mesh(mesh) => Some(mesh.texture_id),
            _ => None,
        })
        .collect();

    assert!(
        painted.contains(&composite),
        "the old composite stands in while a layer has no texture"
    );
    assert!(
        !painted.contains(&placeholder),
        "the canvas does not flash transparent layer pixels over it"
    );
}

#[test]
fn test_plain_scroll_over_the_canvas_does_not_zoom() {
    let ctx = editor_context();
    let mut state = test_state(400, 300);
    run_frame(&ctx, &mut state, Vec::new());
    state.set_zoom(5.0);
    run_frame(&ctx, &mut state, Vec::new());
    let canvas = crate::test_support::widget_rect("canvas").expect("the canvas is recorded");
    let zoom = state.zoom;
    let pan = state.pan;

    run_frame(
        &ctx,
        &mut state,
        vec![
            egui::Event::PointerMoved(canvas.center()),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, 40.0),
                modifiers: egui::Modifiers::default(),
            },
        ],
    );

    assert_eq!(state.zoom, zoom, "a plain scroll must not zoom the canvas");
    assert!(
        state.pan[1] > pan[1],
        "a plain scroll must pan the overflowing image: {:?} vs {pan:?}",
        state.pan
    );
}
