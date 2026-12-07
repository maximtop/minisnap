use std::sync::Arc;

use egui::epaint::Mesh;

use super::*;

fn collect_meshes(shape: &egui::Shape, meshes: &mut Vec<Arc<Mesh>>) {
    match shape {
        egui::Shape::Mesh(mesh) => meshes.push(Arc::clone(mesh)),
        egui::Shape::Vec(shapes) => {
            for shape in shapes {
                collect_meshes(shape, meshes);
            }
        }
        _ => {}
    }
}

#[test]
fn test_tray_icon_decodes_to_36_px_with_a_visible_glyph_and_transparent_corners() {
    let image = tray_icon_rgba().expect("the embedded tray image decodes");

    assert_eq!(
        (image.width(), image.height()),
        (36, 36),
        "the tray image is the 2x template at 36 pixels"
    );
    assert!(
        image.pixels().any(|pixel| pixel[3] > 0),
        "the tray image must draw at least one visible pixel"
    );

    let last = image.width() - 1;
    for (x, y) in [(0, 0), (last, 0), (0, last), (last, last)] {
        assert_eq!(
            image.get_pixel(x, y)[3],
            0,
            "the tray image must keep corner ({x}, {y}) transparent"
        );
    }
}

#[test]
fn test_paint_draws_the_icon_with_the_given_tint() {
    let ctx = egui::Context::default();
    install(&ctx).expect("the embedded icon masks install");

    let tint = egui::Color32::from_rgb(0x0e, 0x12, 0x17);
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(200.0, 200.0),
        )),
        ..Default::default()
    };
    let output = ctx.run(input, |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            paint(ui, Icon::Undo, ui.max_rect(), tint);
        });
    });

    let mut meshes = Vec::new();
    for clipped in &output.shapes {
        collect_meshes(&clipped.shape, &mut meshes);
    }

    assert_eq!(meshes.len(), 1, "one painted icon draws one textured mesh");
    let mesh = &meshes[0];
    assert!(!mesh.vertices.is_empty(), "the icon mesh holds vertices");
    for vertex in &mesh.vertices {
        assert_eq!(vertex.color, tint, "every icon vertex takes the tint");
    }

    let installed = ctx
        .data(|data| data.get_temp::<Arc<IconTextures>>(textures_id()))
        .and_then(|textures| textures.get(&Icon::Undo).cloned())
        .expect("install keeps the undo texture on the context");
    assert_eq!(
        mesh.texture_id,
        installed.id(),
        "the icon mesh must sample the icon's own texture"
    );
}

#[test]
fn test_every_icon_mask_decodes_with_visible_ink() {
    for icon in Icon::ALL {
        let image = image::load_from_memory(icon.png())
            .unwrap_or_else(|err| panic!("the {icon:?} icon mask decodes: {err}"))
            .to_rgba8();
        assert_eq!(
            (image.width(), image.height()),
            (40, 40),
            "the {icon:?} mask keeps the rendered size"
        );
        assert!(
            image.pixels().any(|pixel| pixel[3] > 0),
            "the {icon:?} mask contains visible ink"
        );
    }
}
