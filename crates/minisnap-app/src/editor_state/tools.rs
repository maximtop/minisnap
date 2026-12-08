use minisnap_core::document::Annotation;

/// Default width of arrow strokes in image pixels.
pub const DEFAULT_STROKE_WIDTH: f32 = 4.0;
/// Default width of highlight strokes in image pixels.
pub const DEFAULT_HIGHLIGHT_WIDTH: f32 = 24.0;
/// Default size of text labels in image pixels.
pub const DEFAULT_FONT_SIZE: f32 = 24.0;
/// Default gaussian sigma of a blur annotation, in image pixels.
pub const DEFAULT_BLUR_STRENGTH: f32 = 24.0;
/// Distance from the text box top edge to its rotation handle, in points.
pub const TEXT_ROTATION_HANDLE_OFFSET_POINTS: f32 = 24.0;
/// Rotation increment in degrees used while Shift is held.
pub const TEXT_ROTATION_SNAP_DEGREES: f32 = 15.0;

/// Preset colors offered by the toolbar.
pub const COLOR_SWATCHES: [(&str, [u8; 4]); 6] = [
    ("Red", [229, 57, 53, 255]),
    ("Yellow", [253, 216, 53, 255]),
    ("Green", [67, 160, 71, 255]),
    ("Blue", [30, 136, 229, 255]),
    ("Black", [33, 33, 33, 255]),
    ("White", [255, 255, 255, 255]),
];

/// Annotation tool selected in the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ToolKind {
    /// Select, move, and proportionally resize image layers.
    Select,
    #[default]
    Arrow,
    Rectangle,
    Ellipse,
    Highlight,
    Text,
    Callout,
    Blur,
    Crop,
    Resize,
}

/// Size field a selected annotation previews.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SizeKind {
    Stroke,
    Font,
    Strength,
}

pub(super) fn with_size(annotation: &Annotation, kind: SizeKind, size: f32) -> Annotation {
    match (kind, annotation) {
        (
            SizeKind::Stroke,
            Annotation::Arrow {
                start, end, color, ..
            },
        ) => Annotation::Arrow {
            start: *start,
            end: *end,
            color: *color,
            stroke_width: size,
        },
        (
            SizeKind::Stroke,
            Annotation::Rectangle {
                rect,
                color,
                filled,
                ..
            },
        ) => Annotation::Rectangle {
            rect: *rect,
            color: *color,
            stroke_width: size,
            filled: *filled,
        },
        (
            SizeKind::Stroke,
            Annotation::Ellipse {
                rect,
                color,
                filled,
                ..
            },
        ) => Annotation::Ellipse {
            rect: *rect,
            color: *color,
            stroke_width: size,
            filled: *filled,
        },
        (
            SizeKind::Font,
            Annotation::Text {
                position,
                content,
                color,
                rotation_radians,
                ..
            },
        ) => Annotation::Text {
            position: *position,
            content: content.clone(),
            color: *color,
            font_size: size,
            rotation_radians: *rotation_radians,
        },
        (
            SizeKind::Font,
            Annotation::Callout {
                anchor,
                head,
                content,
                color,
                ..
            },
        ) => Annotation::Callout {
            anchor: *anchor,
            head: *head,
            content: content.clone(),
            color: *color,
            font_size: size,
        },
        (SizeKind::Strength, Annotation::Blur { rect, .. }) => Annotation::Blur {
            rect: *rect,
            strength: size,
        },
        _ => annotation.clone(),
    }
}

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tests;
