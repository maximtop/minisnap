use super::super::ToolKind;
use super::super::test_helpers::editor;
use super::*;
use minisnap_core::document::Annotation;

#[test]
fn test_crop_draft_clamps_and_confirm_crop_shifts_annotations_and_bumps_revision() {
    let mut state = editor(100, 80);
    state
        .document
        .apply(EditCommand::AddAnnotation(Annotation::Arrow {
            start: [20.0, 25.0],
            end: [30.0, 35.0],
            color: [255, 0, 0, 255],
            stroke_width: 4.0,
        }))
        .expect("the annotation is added");

    let draft = CropDraft {
        anchor: [10.5, 20.2],
        current: [50.9, 60.4],
    };
    assert_eq!(
        draft.to_crop_rect(100, 80),
        Some(minisnap_core::document::CropRect {
            x: 10,
            y: 20,
            width: 41,
            height: 41,
        })
    );

    let clamped = CropDraft {
        anchor: [90.0, 70.0],
        current: [200.0, 200.0],
    };
    assert_eq!(
        clamped.to_crop_rect(100, 80),
        Some(minisnap_core::document::CropRect {
            x: 90,
            y: 70,
            width: 10,
            height: 10,
        })
    );

    let empty = CropDraft {
        anchor: [40.0, 40.0],
        current: [40.0, 40.0],
    };
    assert_eq!(empty.to_crop_rect(100, 80), None);

    assert_eq!(state.texture_key().revision, 0);
    state.active_draft = Some(ActiveDraft::Crop { draft, drag: None });
    assert!(state.confirm_crop().expect("the crop succeeds"));

    assert_eq!((state.document.width(), state.document.height()), (41, 41));
    assert_eq!(state.texture_key().revision, 1);

    match &state.document.annotations[0] {
        Annotation::Arrow { start, end, .. } => {
            assert_eq!(*start, [10.0, 5.0]);
            assert_eq!(*end, [20.0, 15.0]);
        }
        other => panic!("expected an arrow, got {other:?}"),
    }

    assert!(!state.confirm_crop().expect("no draft is a no-op"));
    assert_eq!(state.texture_key().revision, 1);
}

#[test]
fn test_crop_draft_rejects_a_drag_outside_each_image_edge() {
    let image = [100_u32, 80_u32];
    let cases = [
        (
            "a drag wholly right of the image",
            CropDraft {
                anchor: [110.0, 20.0],
                current: [150.0, 40.0],
            },
        ),
        (
            "a drag wholly left of the image",
            CropDraft {
                anchor: [-40.0, 20.0],
                current: [-10.0, 40.0],
            },
        ),
        (
            "a drag wholly below the image",
            CropDraft {
                anchor: [20.0, 90.0],
                current: [40.0, 120.0],
            },
        ),
        (
            "a drag wholly above the image",
            CropDraft {
                anchor: [20.0, -40.0],
                current: [40.0, -10.0],
            },
        ),
        (
            "a drag touching the right edge from outside",
            CropDraft {
                anchor: [100.0, 20.0],
                current: [150.0, 40.0],
            },
        ),
        (
            "a drag touching the left edge from outside",
            CropDraft {
                anchor: [-20.0, 20.0],
                current: [0.0, 40.0],
            },
        ),
        (
            "a drag touching the bottom edge from outside",
            CropDraft {
                anchor: [20.0, 80.0],
                current: [40.0, 120.0],
            },
        ),
        (
            "a drag touching the top edge from outside",
            CropDraft {
                anchor: [20.0, -40.0],
                current: [40.0, 0.0],
            },
        ),
    ];

    for (description, draft) in cases {
        assert_eq!(
            draft.to_crop_rect(image[0], image[1]),
            None,
            "{description} has no positive-area overlap"
        );
    }

    let zero = CropDraft {
        anchor: [0.0, 0.0],
        current: [10.0, 10.0],
    };
    assert_eq!(
        zero.to_crop_rect(0, 0),
        None,
        "a zero-size image has no area to select"
    );
}

#[test]
fn test_crop_draft_keeps_the_intersection_of_a_partly_outside_drag() {
    let outside = CropDraft {
        anchor: [-10.0, -10.0],
        current: [30.5, 20.5],
    };
    assert_eq!(
        outside.to_crop_rect(100, 80),
        Some(CropRect {
            x: 0,
            y: 0,
            width: 31,
            height: 21,
        }),
        "the drag keeps the part inside the image"
    );

    let beyond = CropDraft {
        anchor: [70.5, 60.2],
        current: [150.0, 120.0],
    };
    assert_eq!(
        beyond.to_crop_rect(100, 80),
        Some(CropRect {
            x: 70,
            y: 60,
            width: 30,
            height: 20,
        }),
        "the drag stops at the far image edges"
    );
}

#[test]
fn test_confirm_crop_outside_the_image_changes_nothing() {
    let mut state = editor(100, 80);
    state.active_draft = Some(ActiveDraft::Crop {
        draft: CropDraft {
            anchor: [110.0, 20.0],
            current: [150.0, 40.0],
        },
        drag: None,
    });

    assert!(
        !state
            .confirm_crop()
            .expect("a drag with no overlap cannot be applied"),
        "confirm_crop must report that it cropped nothing"
    );
    assert_eq!((state.document.width(), state.document.height()), (100, 80));
    assert_eq!(state.texture_key().revision, 0);
    assert!(
        state.active_draft.is_none(),
        "confirm_crop takes the unusable draft"
    );
}

fn crop_rect_of(draft: CropDraft, image: [u32; 2]) -> CropRect {
    draft
        .to_crop_rect(image[0], image[1])
        .expect("the selection has an area")
}

#[test]
fn test_crop_handle_drag_changes_only_adjacent_edges() {
    let image = [200, 150];
    let reverse = CropDraft {
        anchor: [120.0, 90.0],
        current: [40.0, 30.0],
    };
    let rect = crop_rect_of(reverse, image);
    assert_eq!(
        rect,
        CropRect {
            x: 40,
            y: 30,
            width: 80,
            height: 60,
        }
    );

    let cases = [
        (
            Corner::TopLeft,
            [40.0, 30.0],
            [30.0, 20.0],
            CropRect {
                x: 30,
                y: 20,
                width: 90,
                height: 70,
            },
        ),
        (
            Corner::TopRight,
            [120.0, 30.0],
            [140.0, 20.0],
            CropRect {
                x: 40,
                y: 20,
                width: 100,
                height: 70,
            },
        ),
        (
            Corner::BottomLeft,
            [40.0, 90.0],
            [30.0, 110.0],
            CropRect {
                x: 30,
                y: 30,
                width: 90,
                height: 80,
            },
        ),
        (
            Corner::BottomRight,
            [120.0, 90.0],
            [140.0, 110.0],
            CropRect {
                x: 40,
                y: 30,
                width: 100,
                height: 80,
            },
        ),
    ];

    for (corner, press, pointer, expected) in cases {
        let drag = CropDrag::begin(Some(rect), press, 1.0);
        assert_eq!(drag.hit(), CropHit::Corner(corner));
        assert_eq!(crop_rect_of(drag.draft_at(pointer, image), image), expected);
    }
}

#[test]
fn test_crop_resize_past_anchor_flips_selection() {
    let image = [200, 150];
    let rect = CropRect {
        x: 40,
        y: 30,
        width: 80,
        height: 60,
    };

    let drag = CropDrag::begin(Some(rect), [40.0, 30.0], 1.0);
    match drag {
        CropDrag::Resize {
            corner: Corner::TopLeft,
            anchor,
            ..
        } => assert_eq!(anchor, [120.0, 90.0]),
        other => panic!("the top-left press must resize, got {other:?}"),
    }

    let flipped = drag.draft_at([140.0, 110.0], image);
    assert_eq!(flipped.anchor, [120.0, 90.0], "the opposite corner stays");
    assert_eq!(
        crop_rect_of(flipped, image),
        CropRect {
            x: 120,
            y: 90,
            width: 20,
            height: 20,
        }
    );

    // A press inside the handle keeps its offset while crossing the anchor.
    let grabbed = CropDrag::begin(Some(rect), [114.0, 84.0], 1.0);
    assert_eq!(
        crop_rect_of(grabbed.draft_at([20.0, 10.0], image), image),
        CropRect {
            x: 26,
            y: 16,
            width: 14,
            height: 14,
        },
        "the corner follows the pointer from where it was grabbed"
    );
}

#[test]
fn test_crop_resize_keeps_the_press_offset() {
    let image = [200, 150];
    let rect = CropRect {
        x: 40,
        y: 30,
        width: 80,
        height: 60,
    };

    // The press sits 5 px up and left of the bottom-right corner.
    let drag = CropDrag::begin(Some(rect), [115.0, 85.0], 1.0);
    assert_eq!(drag.hit(), CropHit::Corner(Corner::BottomRight));
    assert_eq!(
        crop_rect_of(drag.draft_at([125.0, 95.0], image), image),
        CropRect {
            x: 40,
            y: 30,
            width: 90,
            height: 70,
        },
        "the first move must move the corner by the pointer delta, not jump to it"
    );
}

#[test]
fn test_crop_move_preserves_size_and_stops_at_image_edges() {
    let image = [200, 150];
    let rect = CropRect {
        x: 40,
        y: 30,
        width: 80,
        height: 60,
    };
    let drag = CropDrag::begin(Some(rect), [60.0, 50.0], 1.0);
    assert_eq!(drag.hit(), CropHit::Inside);

    let moved = |pointer: [f32; 2]| crop_rect_of(drag.draft_at(pointer, image), image);

    assert_eq!(
        moved([60.4, 49.6]),
        rect,
        "under half a pixel rounds to no displacement"
    );
    assert_eq!(
        moved([63.7, 52.6]),
        CropRect {
            x: 44,
            y: 33,
            width: 80,
            height: 60,
        },
        "a larger motion moves by whole pixels and keeps the size"
    );
    assert_eq!(
        moved([1000.0, 1000.0]),
        CropRect {
            x: 120,
            y: 90,
            width: 80,
            height: 60,
        },
        "the right and bottom edges stop at the image bounds"
    );
    assert_eq!(
        moved([-1000.0, -1000.0]),
        CropRect {
            x: 0,
            y: 0,
            width: 80,
            height: 60,
        },
        "the left and top edges stop at zero"
    );
    assert_eq!(
        moved([70.0, 60.0]),
        CropRect {
            x: 50,
            y: 40,
            width: 80,
            height: 60,
        },
        "moving back from an edge follows the pointer"
    );
}

#[test]
fn test_crop_outside_press_starts_new_selection() {
    let image = [200, 150];
    let rect = CropRect {
        x: 40,
        y: 30,
        width: 80,
        height: 60,
    };

    let drag = CropDrag::begin(Some(rect), [10.0, 10.0], 1.0);
    assert_eq!(drag.hit(), CropHit::Outside);
    assert_eq!(
        drag.draft_at([60.0, 50.0], image).anchor,
        [10.0, 10.0],
        "crossing into the old selection keeps the press as the new anchor"
    );
    assert_eq!(
        crop_rect_of(drag.draft_at([60.0, 50.0], image), image),
        CropRect {
            x: 10,
            y: 10,
            width: 50,
            height: 40,
        }
    );

    let fresh = CropDrag::begin(None, [5.0, 5.0], 1.0);
    assert_eq!(fresh.hit(), CropHit::Outside);
    assert!(
        matches!(fresh, CropDrag::New { anchor } if anchor == [5.0, 5.0]),
        "a new selection anchors at the press, not at the first drag position"
    );
}

#[test]
fn test_crop_gesture_leaves_with_the_draft() {
    let rect = CropRect {
        x: 40,
        y: 30,
        width: 80,
        height: 60,
    };
    let drag = CropDrag::begin(Some(rect), [40.0, 30.0], 1.0);
    let live = || {
        let mut state = editor(200, 150);
        state.select_tool(ToolKind::Crop);
        state.active_draft = Some(ActiveDraft::Crop {
            draft: CropDraft {
                anchor: [40.0, 30.0],
                current: [120.0, 90.0],
            },
            drag: Some(drag),
        });
        state
    };

    let mut cancelled = live();
    cancelled.cancel_draft();
    assert!(
        cancelled.active_draft.is_none(),
        "cancel_draft drops the draft and its gesture"
    );

    let mut confirmed = live();
    confirmed.confirm_crop().expect("the crop succeeds");
    assert!(
        confirmed.active_draft.is_none(),
        "confirm_crop drops the draft and its gesture"
    );
}

#[test]
fn test_crop_handle_hit_uses_logical_points_at_image_edge() {
    let rect = CropRect {
        x: 0,
        y: 0,
        width: 60,
        height: 40,
    };

    for (points_per_pixel, boundary) in [(0.5_f32, 20.0_f32), (2.0, 5.0)] {
        let near = 9.5 / points_per_pixel;
        let far = 10.5 / points_per_pixel;
        assert_eq!(
            crop_hit(Some(rect), [-near, -near], points_per_pixel),
            CropHit::Corner(Corner::TopLeft),
            "9.5 points diagonally from the corner still hits at {points_per_pixel} pt/px"
        );
        assert_eq!(
            crop_hit(Some(rect), [boundary, -1.0], points_per_pixel),
            CropHit::Corner(Corner::TopLeft),
            "the square boundary still hits at {points_per_pixel} pt/px"
        );
        assert_eq!(
            crop_hit(Some(rect), [-far, -far], points_per_pixel),
            CropHit::Outside,
            "beyond 10 points the handle misses at {points_per_pixel} pt/px"
        );
    }

    assert_eq!(crop_hit(None, [1.0, 1.0], 1.0), CropHit::Outside);
}

#[test]
fn test_crop_overlapping_hits_choose_nearest_corner() {
    let rect = CropRect {
        x: 10,
        y: 10,
        width: 4,
        height: 4,
    };
    let points_per_pixel = 1.0;

    assert_eq!(
        crop_hit(Some(rect), [13.5, 5.0], points_per_pixel),
        CropHit::Corner(Corner::TopRight),
        "outside the selection the nearest full square wins"
    );
    assert_eq!(
        crop_hit(Some(rect), [12.0, 5.0], points_per_pixel),
        CropHit::Corner(Corner::TopLeft),
        "an exact tie keeps the declaration order"
    );
}

#[test]
fn test_crop_small_selection_keeps_an_inside_centre_and_outside_corners() {
    // 20 × 20 screen points at 1 pt per pixel.
    let rect = CropRect {
        x: 10,
        y: 10,
        width: 20,
        height: 20,
    };
    let points_per_pixel = 1.0;

    assert_eq!(
        crop_hit(Some(rect), [20.0, 20.0], points_per_pixel),
        CropHit::Inside,
        "the centre of a small selection moves it"
    );
    assert_eq!(
        crop_hit(Some(rect), [15.0, 15.0], points_per_pixel),
        CropHit::Corner(Corner::TopLeft),
        "the quarter nearest a corner still resizes"
    );
    assert_eq!(
        crop_hit(Some(rect), [9.0, 9.0], points_per_pixel),
        CropHit::Corner(Corner::TopLeft),
        "a corner is still hit outside the selection"
    );
    assert_eq!(
        crop_hit(Some(rect), [31.0, 31.0], points_per_pixel),
        CropHit::Corner(Corner::BottomRight),
        "a corner is still hit outside the selection"
    );
}
