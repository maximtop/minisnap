use std::sync::OnceLock;

use ab_glyph::{Font, FontArc, PxScale, ScaleFont, point};
use image::{ExtendedColorType, ImageEncoder, RgbaImage, imageops};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::document::{
    Annotation, AnnotationRect, ImageDocument, ImageLayer, PixelRegion, resample_image_region,
};

/// Opacity applied to every highlight annotation, in the preview and on export
/// (~40%).
pub const HIGHLIGHT_ALPHA: u8 = 102;
/// Bundled font used to rasterize text annotations.
pub const EMBEDDED_FONT_BYTES: &[u8] = ttf_noto_sans::REGULAR;
/// The glyph egui substitutes for a code point the bundled face lacks.
///
/// The bundled face has no U+25FB, so egui falls back to this second
/// replacement character. Layout and export use it too, so a missing
/// character measures and draws like a typed `?`.
const REPLACEMENT_CHARACTER: char = '?';

/// Spaces a tab advances in the annotation layout (`epaint::text::TAB_SIZE`).
const TAB_SIZE: usize = 4;

/// Whether epaint drops a character from layout without drawing it.
///
/// Mirrors `epaint::text::font::invisible_char`, including `'\r'`, so the
/// export skips exactly the code points the preview hides.
fn invisible_character(character: char) -> bool {
    matches!(
        character,
        '\r' // CARRIAGE RETURN
            | '\u{200B}' // ZERO WIDTH SPACE
            | '\u{200C}' // ZERO WIDTH NON-JOINER
            | '\u{200D}' // ZERO WIDTH JOINER
            | '\u{200E}' // LEFT-TO-RIGHT MARK
            | '\u{200F}' // RIGHT-TO-LEFT MARK
            | '\u{202A}' // LEFT-TO-RIGHT EMBEDDING
            | '\u{202B}' // RIGHT-TO-LEFT EMBEDDING
            | '\u{202C}' // POP DIRECTIONAL FORMATTING
            | '\u{202D}' // LEFT-TO-RIGHT OVERRIDE
            | '\u{202E}' // RIGHT-TO-LEFT OVERRIDE
            | '\u{2060}' // WORD JOINER
            | '\u{2061}' // FUNCTION APPLICATION
            | '\u{2062}' // INVISIBLE TIMES
            | '\u{2063}' // INVISIBLE SEPARATOR
            | '\u{2064}' // INVISIBLE PLUS
            | '\u{2066}' // LEFT-TO-RIGHT ISOLATE
            | '\u{2067}' // RIGHT-TO-LEFT ISOLATE
            | '\u{2068}' // FIRST STRONG ISOLATE
            | '\u{2069}' // POP DIRECTIONAL ISOLATE
            | '\u{206A}' // INHIBIT SYMMETRIC SWAPPING
            | '\u{206B}' // ACTIVATE SYMMETRIC SWAPPING
            | '\u{206C}' // INHIBIT ARABIC FORM SHAPING
            | '\u{206D}' // ACTIVATE ARABIC FORM SHAPING
            | '\u{206E}' // NATIONAL DIGIT SHAPES
            | '\u{206F}' // NOMINAL DIGIT SHAPES
            | '\u{FEFF}' // ZERO WIDTH NO-BREAK SPACE
    )
}

/// One character resolved the way egui lays it out in the annotation family.
struct AnnotationGlyph {
    /// Outline to build; `None` when the character draws nothing.
    glyph_id: Option<ab_glyph::GlyphId>,
    /// Character the preview lays out for this placement, if it draws ink.
    display_char: Option<char>,
    /// Advance along the line, in image pixels.
    advance: f32,
    /// Glyph the next character kerns against; `None` for no kerning.
    kern_with: Option<ab_glyph::GlyphId>,
}

/// Resolve one character with the same precedence egui uses in the preview.
///
/// A tab advances as [`TAB_SIZE`] spaces, a thin space advances as
/// `min(em / 6, space advance / 2)` with `em` equal to
/// `ascent - descent + line_gap` (epaint's `height_in_points`), an invisible
/// code point draws and advances nothing, and a code point the face lacks
/// falls back to [`REPLACEMENT_CHARACTER`]. A fallback that is missing too
/// draws nothing.
fn annotation_glyph(scaled: &ab_glyph::PxScaleFont<&FontArc>, character: char) -> AnnotationGlyph {
    let font = scaled.font();

    if character == '\t' || character == '\u{2009}' {
        let space = font.glyph_id(' ');
        let space_advance = scaled.h_advance(space);
        let advance = if character == '\t' {
            TAB_SIZE as f32 * space_advance
        } else {
            let em = scaled.ascent() - scaled.descent() + scaled.line_gap();
            (em / 6.0).min(space_advance * 0.5)
        };
        return AnnotationGlyph {
            glyph_id: None,
            display_char: Some(' '),
            advance,
            kern_with: Some(space),
        };
    }

    if invisible_character(character) {
        return AnnotationGlyph {
            glyph_id: None,
            display_char: None,
            advance: 0.0,
            kern_with: None,
        };
    }

    let resolved = font.glyph_id(character);
    let glyph_id = if resolved.0 == 0 {
        font.glyph_id(REPLACEMENT_CHARACTER)
    } else {
        resolved
    };
    let present = glyph_id.0 != 0;

    AnnotationGlyph {
        glyph_id: present.then_some(glyph_id),
        display_char: present.then_some(if resolved.0 == 0 {
            REPLACEMENT_CHARACTER
        } else {
            character
        }),
        advance: if present {
            scaled.h_advance(glyph_id)
        } else {
            0.0
        },
        kern_with: present.then_some(glyph_id),
    }
}

/// Head length as a multiple of the stroke width.
const ARROW_HEAD_LENGTH_FACTOR: f32 = 4.5;
/// Smallest head length, in image pixels.
const MIN_ARROW_HEAD_LENGTH: f32 = 16.0;
/// Largest head length as a fraction of a short arrow's length.
const MAX_ARROW_HEAD_LENGTH_RATIO: f32 = 0.7;
/// Head half-width as a fraction of the head length.
const ARROW_HEAD_HALF_WIDTH_FACTOR: f32 = 0.5;
/// Position of the neck behind the tip, as a fraction of the head length.
const ARROW_NECK_POSITION_FACTOR: f32 = 0.8;
/// Shaft half-width at the neck as a multiple of the stroke width.
const ARROW_NECK_HALF_WIDTH_FACTOR: f32 = 0.8;
/// Largest shaft half-width at the neck, as a fraction of the head length.
const MAX_ARROW_NECK_HALF_WIDTH_RATIO: f32 = 0.225;
/// Shaft half-width at the tail as a multiple of the stroke width.
const ARROW_TAIL_HALF_WIDTH_FACTOR: f32 = 0.2;

/// Triangles of [`ArrowGeometry::points`] that fill the arrow polygon.
pub const ARROW_TRIANGLES: [[u32; 3]; 5] = [[0, 1, 5], [0, 5, 6], [1, 2, 3], [1, 3, 5], [5, 3, 4]];
/// Width of the outline stroked around an arrow, in image pixels.
pub const ARROW_OUTLINE_WIDTH: f32 = 1.0;
/// Smallest edge width around the arrow outline, in image pixels.
const MIN_ARROW_EDGE_WIDTH: f32 = 1.5;
/// Edge width as a multiple of the stroke width.
const ARROW_EDGE_WIDTH_FACTOR: f32 = 0.22;

/// Rec. 709 luma weights, applied to the gamma-encoded color channels.
const EDGE_LUMA_WEIGHTS: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// Luma above which the ink counts as light and takes the near-black edge.
const EDGE_LUMA_THRESHOLD: f32 = 0.7;
/// Edge drawn under a light ink.
const DARK_EDGE_RGB: [u8; 3] = [20, 22, 24];
/// Edge drawn under a dark ink.
const LIGHT_EDGE_RGB: [u8; 3] = [255, 255, 255];

/// Stroke width of the text edge as a fraction of the font size.
const TEXT_EDGE_WIDTH_FACTOR: f32 = 0.16;

/// Screen- or image-space geometry of an arrow annotation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArrowGeometry {
    /// The seven polygon points, tail to tip and back: tail left,
    /// neck left, wing left, tip, wing right, neck right, tail right, with the
    /// sides as seen from tail to tip.
    pub points: [[f32; 2]; 7],
}

/// Smallest arrow length that can be drawn and selected, in image pixels.
pub const MIN_ARROW_LENGTH: f32 = 1.0;

/// Largest distance between an ellipse contour chord and the true ellipse, in
/// image pixels.
pub const ELLIPSE_MAX_CHORD_ERROR: f32 = 0.125;
/// Smallest number of vertices an ellipse contour has.
const ELLIPSE_MIN_VERTICES: usize = 16;
/// The contour is closed with a multiple of four vertices so all four extrema
/// are sampled.
const ELLIPSE_VERTEX_ALIGNMENT: usize = 4;

/// Smallest text-with-arrow stroke width, in image pixels.
pub const MIN_CALLOUT_STROKE_WIDTH: f32 = 1.0;
/// Divisor that turns a callout's font size into its arrow stroke width.
pub const CALLOUT_STROKE_WIDTH_DIVISOR: f32 = 6.0;

/// Width of an ink stroke in image pixels.
///
/// Export never draws thinner than one image pixel, and the preview, bounds and
/// hit testing use this same width so a thin stroke keeps its weight.
pub fn ink_stroke_width(stroke_width: f32) -> f32 {
    stroke_width.max(1.0)
}

/// Closed contour of an ellipse sampled so no chord strays more than
/// [`ELLIPSE_MAX_CHORD_ERROR`] from the true curve.
///
/// The vertex count follows the larger radius and is a multiple of four, so the
/// contour reaches all four extrema. Drawing and outline picking share it.
pub fn ellipse_contour(centre: [f32; 2], radii: [f32; 2]) -> Vec<[f32; 2]> {
    let radius = radii[0].abs().max(radii[1].abs());
    let vertices = if radius <= ELLIPSE_MAX_CHORD_ERROR {
        ELLIPSE_MIN_VERTICES
    } else {
        let step = (1.0 - ELLIPSE_MAX_CHORD_ERROR / radius)
            .clamp(-1.0, 1.0)
            .acos();
        let needed = if step > f32::EPSILON {
            (std::f32::consts::PI / step).ceil() as usize
        } else {
            ELLIPSE_MIN_VERTICES
        };
        needed.max(ELLIPSE_MIN_VERTICES)
    };
    let vertices = vertices.div_ceil(ELLIPSE_VERTEX_ALIGNMENT) * ELLIPSE_VERTEX_ALIGNMENT;

    (0..vertices)
        .map(|index| {
            let angle = std::f32::consts::TAU * index as f32 / vertices as f32;
            [
                centre[0] + radii[0] * angle.cos(),
                centre[1] + radii[1] * angle.sin(),
            ]
        })
        .collect()
}

/// Stroke width of the arrow of a text-with-arrow annotation.
pub fn callout_stroke_width(font_size: f32) -> f32 {
    (font_size.max(1.0) / CALLOUT_STROKE_WIDTH_DIVISOR).max(MIN_CALLOUT_STROKE_WIDTH)
}

/// Whether an arrow from `start` to `end` is long enough to draw.
pub fn arrow_is_drawable(start: [f32; 2], end: [f32; 2]) -> bool {
    let delta = [end[0] - start[0], end[1] - start[1]];
    delta[0] * delta[0] + delta[1] * delta[1] >= MIN_ARROW_LENGTH * MIN_ARROW_LENGTH
}

/// Compute the tapered arrow polygon shared by preview and export.
pub fn compute_arrow_geometry(
    start: [f32; 2],
    end: [f32; 2],
    stroke_width: f32,
) -> Option<ArrowGeometry> {
    let delta = [end[0] - start[0], end[1] - start[1]];
    let length = (delta[0] * delta[0] + delta[1] * delta[1]).sqrt();
    if length <= f32::EPSILON {
        return None;
    }

    let direction = [delta[0] / length, delta[1] / length];
    let perpendicular = [-direction[1], direction[0]];
    let head_length = (stroke_width * ARROW_HEAD_LENGTH_FACTOR)
        .max(MIN_ARROW_HEAD_LENGTH)
        .min(length * MAX_ARROW_HEAD_LENGTH_RATIO);
    let head_half_width = head_length * ARROW_HEAD_HALF_WIDTH_FACTOR;
    let neck = head_length * ARROW_NECK_POSITION_FACTOR;
    let neck_half_width = (stroke_width * ARROW_NECK_HALF_WIDTH_FACTOR)
        .min(head_length * MAX_ARROW_NECK_HALF_WIDTH_RATIO);
    let tail_half_width = stroke_width * ARROW_TAIL_HALF_WIDTH_FACTOR;

    // Distance from the tip along the arrow, and offset to the right of it.
    let point = |distance: f32, offset: f32| {
        [
            end[0] - direction[0] * distance + perpendicular[0] * offset,
            end[1] - direction[1] * distance + perpendicular[1] * offset,
        ]
    };

    Some(ArrowGeometry {
        points: [
            point(length, -tail_half_width),
            point(neck, -neck_half_width),
            point(head_length, -head_half_width),
            point(0.0, 0.0),
            point(head_length, head_half_width),
            point(neck, neck_half_width),
            point(length, tail_half_width),
        ],
    })
}

/// Logical box of a text label, local to its unrotated top-left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextBox {
    /// Width of the widest line and height of all lines, without the contrast
    /// edge.
    pub size: [f32; 2],
    /// Centre of the whole box relative to its top-left corner; the rotation
    /// pivot.
    pub centre: [f32; 2],
}

impl TextBox {
    /// Absolute image-space rotation pivot for a box whose top-left is `position`.
    pub fn pivot_at(&self, position: [f32; 2]) -> [f32; 2] {
        [position[0] + self.centre[0], position[1] + self.centre[1]]
    }
}

/// One character placed on a text label, in unrotated image pixels relative to
/// the label's top-left.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphPlacement {
    /// Index of the character in the original string, in Unicode scalar values.
    /// A line separator LF, and a CR before it, get no placement.
    pub char_index: usize,
    /// Index of the line this character belongs to.
    pub line: usize,
    /// Pen x where the character starts, after kerning with the previous one.
    pub x: f32,
    /// Unrounded advance of the character, in image pixels.
    pub advance: f32,
    /// Source character the preview lays out: the typed character, the `?`
    /// fallback, or a space for a tab and a thin space. It can be `Some(' ')`
    /// with no glyph, and is `None` for invisible code points.
    pub display_char: Option<char>,
    /// Outline to build; `None` when the placement draws no ink.
    glyph_id: Option<ab_glyph::GlyphId>,
}

/// One line of a text label, in Unicode scalar indices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextLine {
    /// Index of the first character of the line.
    pub start: usize,
    /// Index just past the last character, excluding the line separator.
    pub end: usize,
    /// Pen position after the last character, in image pixels.
    pub width: f32,
}

/// Text label geometry shared by measurement, hit testing, crop, preview and
/// export.
///
/// Every coordinate is in unrotated image pixels relative to the label's
/// top-left corner.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLayout {
    /// Logical box of the whole label.
    pub bounds: TextBox,
    /// One placement per source character, including whitespace and invisible
    /// code points, except LF, the CR before it and a final CR.
    pub glyphs: Vec<GlyphPlacement>,
    /// Lines in source order, including empty and trailing ones.
    pub lines: Vec<TextLine>,
    /// Baseline distance from the line top, in image pixels.
    pub ascent: f32,
    /// Distance between two baselines, in image pixels.
    pub line_height: f32,
    /// Requested font size. Measuring floors the effective size at 1 px.
    pub font_size: f32,
}

impl TextLayout {
    /// Local top of the line at `line`, measured from the label's top-left.
    pub fn line_top(&self, line: usize) -> f32 {
        line as f32 * self.line_height
    }

    /// Local baseline of the line at `line`, measured from the label's
    /// top-left.
    pub fn baseline(&self, line: usize) -> f32 {
        self.line_top(line) + self.ascent
    }

    /// Last caret index the source string accepts.
    fn last_caret(&self) -> usize {
        self.lines.last().map_or(0, |line| line.end)
    }

    /// Local top of the caret before the character at `index`.
    ///
    /// A separator maps to the end of the line it terminates, so both
    /// characters of CRLF and an LF share the preceding line end. The index is
    /// clamped to the text, and the returned y is the top of that line.
    pub fn caret_at(&self, index: usize) -> [f32; 2] {
        let index = index.min(self.last_caret());
        let line_index = self
            .lines
            .iter()
            .rposition(|line| line.start <= index)
            .unwrap_or(0);
        let line = &self.lines[line_index];
        let x = if index <= line.start {
            0.0
        } else if index >= line.end {
            line.width
        } else {
            self.glyphs
                .iter()
                .find(|glyph| glyph.line == line_index && glyph.char_index == index)
                .map_or(line.width, |glyph| glyph.x)
        };
        [x, self.line_top(line_index)]
    }

    /// Caret index nearest to a local point, clamped to the line it falls on.
    ///
    /// Stops include both ends of the line; when two stops are equally close,
    /// the later index wins. The line's placements are scanned once.
    pub fn nearest_caret(&self, local: [f32; 2]) -> usize {
        let last_line = self.lines.len().saturating_sub(1) as f32;
        let line_index = (local[1] / self.line_height).floor().clamp(0.0, last_line) as usize;
        let Some(line) = self.lines.get(line_index) else {
            return 0;
        };
        let mut best = line.start;
        let mut best_distance = local[0].abs();
        for glyph in self.glyphs.iter().filter(|glyph| glyph.line == line_index) {
            let distance = (glyph.x - local[0]).abs();
            if distance <= best_distance {
                best_distance = distance;
                best = glyph.char_index;
            }
        }
        let distance = (line.width - local[0]).abs();
        if distance <= best_distance {
            best = line.end;
        }
        best
    }
}

/// The bundled font, parsed once for measurement and hit testing.
fn embedded_font() -> Option<&'static FontArc> {
    static FONT: OnceLock<Option<FontArc>> = OnceLock::new();
    FONT.get_or_init(|| FontArc::try_from_slice(EMBEDDED_FONT_BYTES).ok())
        .as_ref()
}

/// Scalar ranges of the label's lines, split the way preview and export draw
/// them.
///
/// A trailing `\r` before the separator is left out of the rendered range, but
/// still counted in the source indices that follow it.
fn line_ranges(characters: &[char]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut start = 0;
    loop {
        let newline = characters[start..]
            .iter()
            .position(|character| *character == '\n')
            .map(|offset| start + offset);
        let raw_end = newline.unwrap_or(characters.len());
        let end = if raw_end > start && characters[raw_end - 1] == '\r' {
            raw_end - 1
        } else {
            raw_end
        };
        ranges.push((start, end));
        match newline {
            Some(index) => start = index + 1,
            None => return ranges,
        }
    }
}

fn layout_with_font(font: &FontArc, content: &str, font_size: f32) -> TextLayout {
    let scaled = font.as_scaled(PxScale::from(font_size.max(1.0)));
    let ascent = scaled.ascent();
    let line_height = text_line_height(font_size);
    let characters: Vec<char> = content.chars().collect();
    let mut glyphs = Vec::new();
    let mut lines = Vec::new();

    for (line, (start, end)) in line_ranges(&characters).into_iter().enumerate() {
        let mut pen = 0.0_f32;
        let mut previous = None;
        for (char_index, character) in characters.iter().enumerate().take(end).skip(start) {
            let glyph = annotation_glyph(&scaled, *character);
            if let (Some(previous), Some(kern_with)) = (previous, glyph.kern_with) {
                pen += scaled.kern(previous, kern_with);
            }
            glyphs.push(GlyphPlacement {
                char_index,
                line,
                x: pen,
                advance: glyph.advance,
                display_char: glyph.display_char,
                glyph_id: glyph.glyph_id,
            });
            pen += glyph.advance;
            previous = glyph.kern_with;
        }
        lines.push(TextLine {
            start,
            end,
            width: pen,
        });
    }

    let width = lines.iter().map(|line| line.width).fold(0.0, f32::max);
    let height =
        (lines.len().saturating_sub(1)) as f32 * line_height + (scaled.ascent() - scaled.descent());
    TextLayout {
        bounds: TextBox {
            size: [width, height],
            centre: [width / 2.0, height / 2.0],
        },
        glyphs,
        lines,
        ascent,
        line_height,
        font_size,
    }
}

/// Lay out a text label with the bundled face, measuring and placing every
/// character the way preview and export share.
///
/// Returns `None` when the bundled font cannot be loaded.
pub fn layout_text(content: &str, font_size: f32) -> Option<TextLayout> {
    let font = embedded_font()?;
    Some(layout_with_font(font, content, font_size))
}

/// Measure the logical box of a text label.
///
/// The width is the widest line, advanced with kerning pairs and including
/// spaces. The height covers every line at [`text_line_height`] plus one
/// ascent-to-descent line, and leaves the contrast edge out. Returns `None`
/// when the bundled font cannot be loaded.
pub fn measure_text_box(content: &str, font_size: f32) -> Option<TextBox> {
    Some(layout_text(content, font_size)?.bounds)
}

/// Geometry of a text-with-arrow annotation, shared by preview, export,
/// picking, and bounds.
#[derive(Debug, Clone, PartialEq)]
pub struct CalloutGeometry {
    /// Unrotated top-left corner of the text block.
    pub position: [f32; 2],
    /// Text laid out with the bundled face.
    pub layout: TextLayout,
    /// Where the arrow leaves the text block: the text-box edge on the ray to
    /// the head. When no ray meets an edge, it is the anchor: that happens when
    /// the head sits inside the text block, when the segment is too short, and
    /// when the head coincides with the anchor.
    pub tail: [f32; 2],
    /// Arrow tip.
    pub head: [f32; 2],
    /// Arrow polygon, absent when the head sits inside the text block or the
    /// segment is too short to draw.
    pub arrow: Option<ArrowGeometry>,
}

/// Lay out a callout whose text is centred on `anchor`, with an arrow from the
/// text block edge to `head`.
///
/// Returns `None` when the bundled font cannot be loaded.
pub fn callout_geometry(
    anchor: [f32; 2],
    head: [f32; 2],
    content: &str,
    font_size: f32,
) -> Option<CalloutGeometry> {
    let layout = layout_text(content, font_size)?;
    Some(callout_geometry_with_layout(
        anchor, head, &layout, font_size,
    ))
}

/// Place a callout whose text is already laid out.
///
/// Use this when the caller measured the same content and font size for the
/// label, so the arrow does not lay the text out a second time.
pub fn callout_geometry_with_layout(
    anchor: [f32; 2],
    head: [f32; 2],
    layout: &TextLayout,
    font_size: f32,
) -> CalloutGeometry {
    let position = [
        anchor[0] - layout.bounds.centre[0],
        anchor[1] - layout.bounds.centre[1],
    ];
    let delta = [head[0] - anchor[0], head[1] - anchor[1]];
    let half = [layout.bounds.size[0] * 0.5, layout.bounds.size[1] * 0.5];

    // Distance along the anchor-to-head ray to the first text-box edge. A zero
    // delta axis never meets an edge, so it contributes no limit.
    let mut reach = f32::INFINITY;
    for axis in 0..2 {
        if delta[axis].abs() > f32::EPSILON {
            reach = reach.min(half[axis] / delta[axis].abs());
        }
    }
    let tail = if reach.is_finite() {
        [anchor[0] + delta[0] * reach, anchor[1] + delta[1] * reach]
    } else {
        anchor
    };
    let arrow = if reach < 1.0 && arrow_is_drawable(tail, head) {
        compute_arrow_geometry(tail, head, callout_stroke_width(font_size))
    } else {
        None
    };

    CalloutGeometry {
        position,
        layout: layout.clone(),
        tail,
        head,
        arrow,
    }
}

/// Rotate `point` clockwise around `centre` by `radians` in image coordinates.
pub fn rotate_about(point: [f32; 2], centre: [f32; 2], radians: f32) -> [f32; 2] {
    let (sin, cos) = radians.sin_cos();
    let delta = [point[0] - centre[0], point[1] - centre[1]];
    [
        centre[0] + delta[0] * cos - delta[1] * sin,
        centre[1] + delta[0] * sin + delta[1] * cos,
    ]
}

/// Index of the topmost selectable annotation under an image-space point.
///
/// Ink draws above every pixel effect, so its hit test comes first and keeps
/// reverse insertion order inside the ink layer. Effects are tried afterwards
/// in reverse insertion order. `tolerance` is in image pixels and widens the hit
/// area around the arrow shaft and the text box. Highlight annotations have no
/// hit area.
pub fn hit_test_annotations(
    annotations: &[Annotation],
    point: [f32; 2],
    tolerance: f32,
) -> Option<usize> {
    let hit = |annotation: &Annotation| match annotation {
        Annotation::Arrow {
            start,
            end,
            stroke_width,
            ..
        } => arrow_hit(*start, *end, *stroke_width, point, tolerance),
        Annotation::Text {
            position,
            content,
            font_size,
            rotation_radians,
            ..
        } => text_box_hit(
            *position,
            content,
            *font_size,
            *rotation_radians,
            point,
            tolerance,
        ),
        Annotation::Rectangle {
            rect,
            stroke_width,
            filled,
            ..
        } => box_hit(*rect, *stroke_width, *filled, point, tolerance),
        Annotation::Ellipse {
            rect,
            stroke_width,
            filled,
            ..
        } => ellipse_hit(*rect, *stroke_width, *filled, point, tolerance),
        Annotation::Callout {
            anchor,
            head,
            content,
            font_size,
            ..
        } => callout_hit(*anchor, *head, content, *font_size, point, tolerance),
        Annotation::Blur { rect, .. } | Annotation::Spotlight { rect } => rect.contains(point),
        Annotation::Highlight { .. } => false,
    };

    annotations
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, annotation)| annotation.is_ink())
        .find(|(_, annotation)| hit(annotation))
        .map(|(index, _)| index)
        .or_else(|| {
            annotations
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, annotation)| annotation.is_pixel_effect())
                .find(|(_, annotation)| hit(annotation))
                .map(|(index, _)| index)
        })
}

fn callout_hit(
    anchor: [f32; 2],
    head: [f32; 2],
    content: &str,
    font_size: f32,
    point: [f32; 2],
    tolerance: f32,
) -> bool {
    let Some(geometry) = callout_geometry(anchor, head, content, font_size) else {
        return false;
    };
    text_box_hit(geometry.position, content, font_size, 0.0, point, tolerance)
        || geometry.arrow.as_ref().is_some_and(|arrow| {
            arrow_geometry_hit(arrow, callout_stroke_width(font_size), point, tolerance)
        })
}

fn box_hit(
    rect: AnnotationRect,
    stroke_width: f32,
    filled: bool,
    point: [f32; 2],
    tolerance: f32,
) -> bool {
    if filled && rect.contains(point) {
        return true;
    }
    let reach = ink_stroke_width(stroke_width) * 0.5 + tolerance;
    let corners = rect.corners();
    (0..corners.len()).any(|index| {
        distance_to_segment(point, corners[index], corners[(index + 1) % corners.len()]) <= reach
    })
}

fn ellipse_hit(
    rect: AnnotationRect,
    stroke_width: f32,
    filled: bool,
    point: [f32; 2],
    tolerance: f32,
) -> bool {
    let centre = rect.centre();
    let radii = [rect.width() * 0.5, rect.height() * 0.5];
    if radii[0] <= f32::EPSILON || radii[1] <= f32::EPSILON {
        return false;
    }
    if filled {
        let dx = (point[0] - centre[0]) / radii[0];
        let dy = (point[1] - centre[1]) / radii[1];
        if dx * dx + dy * dy <= 1.0 {
            return true;
        }
    }
    let reach = ink_stroke_width(stroke_width) * 0.5 + tolerance;
    let contour = ellipse_contour(centre, radii);
    (0..contour.len()).any(|index| {
        distance_to_segment(point, contour[index], contour[(index + 1) % contour.len()]) <= reach
    })
}

fn text_box_hit(
    position: [f32; 2],
    content: &str,
    font_size: f32,
    rotation_radians: f32,
    point: [f32; 2],
    tolerance: f32,
) -> bool {
    let Some(text_box) = measure_text_box(content, font_size) else {
        return false;
    };
    let centre = text_box.pivot_at(position);
    let local = rotate_about(point, centre, -rotation_radians);
    let local = [local[0] - position[0], local[1] - position[1]];
    local[0] >= -tolerance
        && local[0] <= text_box.size[0] + tolerance
        && local[1] >= -tolerance
        && local[1] <= text_box.size[1] + tolerance
}

fn arrow_hit(
    start: [f32; 2],
    end: [f32; 2],
    stroke_width: f32,
    point: [f32; 2],
    tolerance: f32,
) -> bool {
    let Some(geometry) = compute_arrow_geometry(start, end, stroke_width) else {
        return false;
    };
    arrow_geometry_hit(&geometry, stroke_width, point, tolerance)
}

/// Whether a point hits an arrow polygon that is actually drawn.
fn arrow_geometry_hit(
    geometry: &ArrowGeometry,
    stroke_width: f32,
    point: [f32; 2],
    tolerance: f32,
) -> bool {
    let points = geometry.points;

    let tail = midpoint(points[0], points[6]);
    let neck = midpoint(points[1], points[5]);
    let tail_half_width = distance(points[0], points[6]) / 2.0;
    let neck_half_width = distance(points[1], points[5]) / 2.0;
    let axis = [neck[0] - tail[0], neck[1] - tail[1]];
    let axis_length_squared = dot(axis, axis);

    // A collapsed tail-to-neck segment still counts through its tail width.
    let t = if axis_length_squared <= f32::EPSILON {
        0.0
    } else {
        (dot([point[0] - tail[0], point[1] - tail[1]], axis) / axis_length_squared).clamp(0.0, 1.0)
    };
    let closest = [tail[0] + axis[0] * t, tail[1] + axis[1] * t];
    let half_width = tail_half_width + (neck_half_width - tail_half_width) * t;
    if distance(point, closest) <= half_width + tolerance {
        return true;
    }

    let head_reach = tolerance + arrow_edge_pass_width(stroke_width) / 2.0;
    ARROW_TRIANGLES[2..].iter().any(|&[a, b, c]| {
        point_near_triangle(
            point,
            points[a as usize],
            points[b as usize],
            points[c as usize],
            head_reach,
        )
    })
}

fn midpoint(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn dot(a: [f32; 2], b: [f32; 2]) -> f32 {
    a[0] * b[0] + a[1] * b[1]
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    let delta = [a[0] - b[0], a[1] - b[1]];
    dot(delta, delta).sqrt()
}

/// Whether `point` is inside a triangle or within `reach` of one of its edges.
///
/// The contrast edge of a thick arrow shows outside the head polygon, so the
/// head stays selectable through that drawn outline.
fn point_near_triangle(point: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2], reach: f32) -> bool {
    point_in_triangle(point, a, b, c)
        || [(a, b), (b, c), (c, a)]
            .iter()
            .any(|(from, to)| distance_to_segment(point, *from, *to) <= reach)
}

/// Distance from `point` to the segment from `from` to `to`.
fn distance_to_segment(point: [f32; 2], from: [f32; 2], to: [f32; 2]) -> f32 {
    let edge = [to[0] - from[0], to[1] - from[1]];
    let length_squared = dot(edge, edge);
    let t = if length_squared <= f32::EPSILON {
        0.0
    } else {
        (dot([point[0] - from[0], point[1] - from[1]], edge) / length_squared).clamp(0.0, 1.0)
    };
    distance(point, [from[0] + edge[0] * t, from[1] + edge[1] * t])
}

/// Whether `point` is inside a triangle, counting its edges and corners.
fn point_in_triangle(point: [f32; 2], a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> bool {
    let edges = [(a, b), (b, c), (c, a)];
    let mut has_negative = false;
    let mut has_positive = false;
    for (from, to) in edges {
        let edge = [to[0] - from[0], to[1] - from[1]];
        let offset = [point[0] - from[0], point[1] - from[1]];
        let cross = edge[0] * offset[1] - edge[1] * offset[0];
        has_negative |= cross < 0.0;
        has_positive |= cross > 0.0;
    }
    !(has_negative && has_positive)
}

/// How far the contrast edge shows on each side of an arrow outline, in image
/// pixels.
fn arrow_edge_width(stroke_width: f32) -> f32 {
    (stroke_width * ARROW_EDGE_WIDTH_FACTOR).max(MIN_ARROW_EDGE_WIDTH)
}

/// Stroke width of the edge pass drawn under an arrow, in image pixels: the
/// outline plus the edge on both of its sides.
pub fn arrow_edge_pass_width(stroke_width: f32) -> f32 {
    ARROW_OUTLINE_WIDTH + 2.0 * arrow_edge_width(stroke_width)
}

/// Edge color that keeps an annotation readable on its background: near-black
/// under a light ink and white under a dark one. The ink's alpha is kept.
pub fn contrast_edge(color: [u8; 4]) -> [u8; 4] {
    let luma: f32 = (0..3)
        .map(|channel| f32::from(color[channel]) / 255.0 * EDGE_LUMA_WEIGHTS[channel])
        .sum();
    let [red, green, blue] = if luma > EDGE_LUMA_THRESHOLD {
        DARK_EDGE_RGB
    } else {
        LIGHT_EDGE_RGB
    };

    [red, green, blue, color[3]]
}

/// Stroke width of the edge drawn under a text label, in image pixels.
fn text_edge_width(font_size: f32) -> f32 {
    font_size * TEXT_EDGE_WIDTH_FACTOR
}

static TEXT_LINE_HEIGHT_FACTOR: OnceLock<Option<f32>> = OnceLock::new();

/// Distance between two baselines of a multi-line text annotation, in image
/// pixels.
pub fn text_line_height(font_size: f32) -> f32 {
    let factor = *TEXT_LINE_HEIGHT_FACTOR.get_or_init(|| {
        FontArc::try_from_slice(EMBEDDED_FONT_BYTES)
            .ok()
            .map(|font| line_height_factor(&font))
    });
    font_size.max(1.0) * factor.unwrap_or(1.0)
}

fn line_height_factor(font: &FontArc) -> f32 {
    let scaled = font.as_scaled(PxScale::from(1.0));
    scaled.height() + scaled.line_gap()
}

static TEXT_EGUI_SIZE_FACTOR: OnceLock<Option<f32>> = OnceLock::new();

/// Font size for egui that renders the bundled font at the same size as
/// ab_glyph's [`PxScale`] for `font_size`.
pub fn egui_text_size(font_size: f32) -> f32 {
    let factor = *TEXT_EGUI_SIZE_FACTOR.get_or_init(|| {
        FontArc::try_from_slice(EMBEDDED_FONT_BYTES)
            .ok()
            .and_then(|font| Some(font.units_per_em()? / font.height_unscaled()))
    });
    font_size.max(1.0) * factor.unwrap_or(1.0)
}

/// How far the text edge shows outside a glyph, in image pixels.
pub fn text_edge_reach(font_size: f32) -> f32 {
    text_edge_width(font_size) / 2.0
}

/// Bounding box of one annotation in image pixels, including the contrast edge.
///
/// Returns `None` for geometry that paints nothing.
pub(crate) fn annotation_bounds(
    annotation: &Annotation,
) -> Result<Option<tiny_skia::Rect>, RenderError> {
    match annotation {
        Annotation::Arrow {
            start,
            end,
            stroke_width,
            ..
        } => {
            let Some(geometry) = compute_arrow_geometry(*start, *end, *stroke_width) else {
                return Ok(None);
            };
            Ok(bounds_around_points(
                &geometry.points,
                arrow_edge_pass_width(*stroke_width) / 2.0,
            ))
        }
        Annotation::Highlight {
            points,
            stroke_width,
            ..
        } => Ok(bounds_around_points(
            points,
            stroke_for(*stroke_width).width / 2.0,
        )),
        Annotation::Text {
            position,
            content,
            font_size,
            rotation_radians,
            ..
        } => {
            let font = embedded_font().ok_or_else(|| {
                RenderError::FontLoad("the embedded font could not be parsed".to_string())
            })?;
            let layout = layout_with_font(font, content, *font_size);
            let Some(path) = text_path(font, *position, &layout) else {
                return Ok(None);
            };
            let path = if *rotation_radians == 0.0 {
                path
            } else {
                let transform = text_transform(&layout, *position, *rotation_radians);
                let Some(rotated) = path.transform(transform) else {
                    return Ok(None);
                };
                rotated
            };
            let Some(bounds) = path.compute_tight_bounds() else {
                return Ok(None);
            };
            let edge = stroke_for(text_edge_width(font_size.max(1.0))).width;
            Ok(padded_bounds(bounds, edge / 2.0))
        }
        Annotation::Rectangle {
            rect, stroke_width, ..
        }
        | Annotation::Ellipse {
            rect, stroke_width, ..
        } => {
            let Some(bounds) = annotation_rect_bounds(*rect) else {
                return Ok(None);
            };
            Ok(padded_bounds(bounds, ink_stroke_width(*stroke_width) * 0.5))
        }
        Annotation::Callout {
            anchor,
            head,
            content,
            font_size,
            ..
        } => {
            let font = embedded_font().ok_or_else(|| {
                RenderError::FontLoad("the embedded font could not be parsed".to_string())
            })?;
            let Some(geometry) = callout_geometry(*anchor, *head, content, *font_size) else {
                return Ok(None);
            };
            let text_bounds =
                text_path(font, geometry.position, &geometry.layout).and_then(|path| {
                    let bounds = path.compute_tight_bounds()?;
                    padded_bounds(bounds, text_edge_width((*font_size).max(1.0)) / 2.0)
                });
            let arrow_bounds = geometry.arrow.as_ref().and_then(|arrow| {
                bounds_around_points(
                    &arrow.points,
                    arrow_edge_pass_width(callout_stroke_width(*font_size)) / 2.0,
                )
            });
            Ok(union_bounds(text_bounds, arrow_bounds))
        }
        Annotation::Blur { rect, .. } | Annotation::Spotlight { rect } => {
            Ok(annotation_rect_bounds(*rect))
        }
    }
}

/// Bounds of an annotation rectangle, or `None` for a degenerate box.
fn annotation_rect_bounds(rect: AnnotationRect) -> Option<tiny_skia::Rect> {
    tiny_skia::Rect::from_ltrb(rect.min[0], rect.min[1], rect.max[0], rect.max[1])
}

fn union_bounds(
    first: Option<tiny_skia::Rect>,
    second: Option<tiny_skia::Rect>,
) -> Option<tiny_skia::Rect> {
    match (first, second) {
        (Some(first), Some(second)) => tiny_skia::Rect::from_ltrb(
            first.left().min(second.left()),
            first.top().min(second.top()),
            first.right().max(second.right()),
            first.bottom().max(second.bottom()),
        ),
        (Some(bounds), None) | (None, Some(bounds)) => Some(bounds),
        (None, None) => None,
    }
}

fn bounds_around_points(points: &[[f32; 2]], pad: f32) -> Option<tiny_skia::Rect> {
    let first = points.first()?;

    let mut min = *first;
    let mut max = *first;
    for point in &points[1..] {
        min[0] = min[0].min(point[0]);
        min[1] = min[1].min(point[1]);
        max[0] = max[0].max(point[0]);
        max[1] = max[1].max(point[1]);
    }

    padded_bounds(
        tiny_skia::Rect::from_ltrb(min[0], min[1], max[0], max[1])?,
        pad,
    )
}

fn padded_bounds(bounds: tiny_skia::Rect, pad: f32) -> Option<tiny_skia::Rect> {
    tiny_skia::Rect::from_ltrb(
        bounds.left() - pad,
        bounds.top() - pad,
        bounds.right() + pad,
        bounds.bottom() + pad,
    )
}

/// Output container for encoded images.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Png,
    Jpeg { quality: u8 },
}

/// Reasons flattening or encoding can fail.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("image dimensions {width}x{height} cannot be rendered")]
    InvalidDimensions { width: u32, height: u32 },
    #[error("could not allocate the render pixmap")]
    PixmapAllocation,
    #[error("could not load the bundled font: {0}")]
    FontLoad(String),
    #[error("could not encode the image: {0}")]
    Encode(String),
}

/// Compose every visible image layer onto transparent pixels of `canvas_size`.
///
/// A single visible layer that fills the canvas at its native pixel size is
/// copied directly, so a single screenshot is not resampled and keeps its exact
/// pixels. Otherwise each scaled layer is resampled with `Lanczos3` and blended
/// bottom to top.
pub fn compose_layers(layers: &[ImageLayer], canvas_size: [u32; 2]) -> RgbaImage {
    let visible: Vec<&ImageLayer> = layers.iter().filter(|layer| layer.visible).collect();

    if let [layer] = visible.as_slice()
        && layer_fills_canvas(layer, canvas_size)
    {
        return (*layer.pixels).clone();
    }

    let mut canvas = RgbaImage::new(canvas_size[0], canvas_size[1]);
    for layer in visible {
        compose_layer(&mut canvas, layer);
    }
    canvas
}

/// Whether a layer sits at the origin and fills the canvas at its own size.
pub(crate) fn layer_fills_canvas(layer: &ImageLayer, canvas_size: [u32; 2]) -> bool {
    layer.rect.min == [0.0, 0.0]
        && layer.pixels.width() == canvas_size[0]
        && layer.pixels.height() == canvas_size[1]
        && layer.rect.width() == canvas_size[0] as f32
        && layer.rect.height() == canvas_size[1] as f32
}

/// Integer pixels one layer covers, from its fractional edges.
///
/// A pixel is covered when its centre lies inside the layer rectangle, the same
/// half-open rule the preview and the pixel effects use. Rounding the origin and
/// the width separately would drop or shift layers thinner than one pixel.
fn layer_pixel_coverage(rect: AnnotationRect) -> Option<(i64, i64, u32, u32)> {
    let start_x = crate::effects::pixel_centre_edge(rect.min[0]);
    let start_y = crate::effects::pixel_centre_edge(rect.min[1]);
    let end_x = crate::effects::pixel_centre_edge(rect.max[0]);
    let end_y = crate::effects::pixel_centre_edge(rect.max[1]);
    let width = (end_x - start_x).max(0.0) as u32;
    let height = (end_y - start_y).max(0.0) as u32;
    if width == 0 || height == 0 {
        return None;
    }
    Some((start_x as i64, start_y as i64, width, height))
}

/// Draw one layer into a composed canvas, resampling when it is scaled.
fn compose_layer(canvas: &mut RgbaImage, layer: &ImageLayer) {
    let Some((x, y, target_width, target_height)) = layer_pixel_coverage(layer.rect) else {
        return;
    };
    if layer.pixels.width() == target_width && layer.pixels.height() == target_height {
        crate::effects::composite_over_at(canvas, &layer.pixels, x, y);
    } else {
        let scaled = crate::document::resample_image(&layer.pixels, target_width, target_height);
        crate::effects::composite_over_at(canvas, &scaled, x, y);
    }
}

/// Compose the visible layers into one rectangle of the canvas.
///
/// The result is exactly `region` of [`compose_layers`] for the same layers:
/// layers outside the region are skipped, and a scaled layer is resampled only
/// where the region covers its target pixels, with the ratio, phase and filter
/// taps of the whole layer.
pub(crate) fn compose_layers_region(
    layers: &[ImageLayer],
    canvas_size: [u32; 2],
    region: PixelRegion,
) -> RgbaImage {
    let (region_x, region_y, region_width, region_height) = region;
    let visible: Vec<&ImageLayer> = layers.iter().filter(|layer| layer.visible).collect();

    if let [layer] = visible.as_slice()
        && layer_fills_canvas(layer, canvas_size)
    {
        return imageops::crop_imm(
            layer.pixels.as_ref(),
            region_x,
            region_y,
            region_width,
            region_height,
        )
        .to_image();
    }

    let mut canvas = RgbaImage::new(region_width, region_height);
    for layer in visible {
        compose_layer_region(&mut canvas, layer, region);
    }
    canvas
}

/// Draw the part of one layer that lands inside `region` into a region canvas.
fn compose_layer_region(canvas: &mut RgbaImage, layer: &ImageLayer, region: PixelRegion) {
    let Some((x, y, target_width, target_height)) = layer_pixel_coverage(layer.rect) else {
        return;
    };
    let (region_x, region_y, region_width, region_height) = region;
    let left = x.max(i64::from(region_x));
    let top = y.max(i64::from(region_y));
    let right = (x + i64::from(target_width)).min(i64::from(region_x + region_width));
    let bottom = (y + i64::from(target_height)).min(i64::from(region_y + region_height));
    if right <= left || bottom <= top {
        return;
    }
    let target_x = (left - x) as u32;
    let target_y = (top - y) as u32;
    let width = (right - left) as u32;
    let height = (bottom - top) as u32;
    let pixels = if layer.pixels.width() == target_width && layer.pixels.height() == target_height {
        imageops::crop_imm(layer.pixels.as_ref(), target_x, target_y, width, height).to_image()
    } else {
        resample_image_region(
            &layer.pixels,
            target_width,
            target_height,
            (target_x, target_y, width, height),
        )
    };
    crate::effects::composite_over_at(
        canvas,
        &pixels,
        left - i64::from(region_x),
        top - i64::from(region_y),
    );
}

/// Draw every annotation onto the pixels the document shows.
///
/// The visible layers compose first, the screenshot then goes through the pixel
/// effects, then the ink a crop froze, and only then the live vector
/// annotations, so ink stays sharp above a blur and a spotlight dim whatever
/// the drawing order.
pub fn flatten_document(doc: &ImageDocument) -> Result<RgbaImage, RenderError> {
    let composed = compose_layers(doc.layers(), [doc.width(), doc.height()]);
    let has_effects = doc.annotations.iter().any(Annotation::is_pixel_effect);
    if !has_effects && doc.frozen_ink.is_none() {
        return bake_annotations(composed, &doc.annotations);
    }

    let composed = compose_document_pixels(&composed, doc.frozen_ink.as_deref(), &doc.annotations);
    if !doc.annotations.iter().any(Annotation::is_ink) {
        return Ok(composed);
    }
    bake_annotations(composed, &doc.annotations)
}

/// Apply the pixel effects and composite the frozen-ink layer, without drawing
/// the live vector annotations.
///
/// The editor's texture source uses this to produce the pixels below its canvas
/// painter.
pub fn compose_document_pixels(
    image: &RgbaImage,
    frozen_ink: Option<&RgbaImage>,
    annotations: &[Annotation],
) -> RgbaImage {
    let mut composed = crate::effects::apply_effects(image, annotations);
    if let Some(layer) = frozen_ink {
        crate::effects::composite_over(&mut composed, layer);
    }
    composed
}

/// Draw annotations over an image and return the new pixels.
pub(crate) fn bake_annotations(
    image: RgbaImage,
    annotations: &[Annotation],
) -> Result<RgbaImage, RenderError> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Err(RenderError::InvalidDimensions { width, height });
    }

    if annotations.is_empty() {
        return Ok(image);
    }

    let mut pixmap = Pixmap::new(width, height).ok_or(RenderError::PixmapAllocation)?;
    copy_premultiplied(&image, &mut pixmap);
    draw_ink(&mut pixmap, annotations)?;
    Ok(unpremultiply(&pixmap))
}

/// Draw the ink annotations onto transparent pixels.
///
/// A crop freezes everything up to its last crossing ink annotation into such a
/// layer, which stays separate from the screenshot base so later pixel effects
/// cannot blur it.
pub(crate) fn bake_ink_layer(
    annotations: &[Annotation],
    width: u32,
    height: u32,
) -> Result<RgbaImage, RenderError> {
    if width == 0 || height == 0 {
        return Err(RenderError::InvalidDimensions { width, height });
    }
    let mut pixmap = Pixmap::new(width, height).ok_or(RenderError::PixmapAllocation)?;
    draw_ink(&mut pixmap, annotations)?;
    Ok(unpremultiply(&pixmap))
}

/// Draw every ink annotation into a premultiplied pixmap.
fn draw_ink(pixmap: &mut Pixmap, annotations: &[Annotation]) -> Result<(), RenderError> {
    let Some(font) = embedded_font() else {
        return Err(RenderError::FontLoad(
            "the embedded font could not be parsed".to_string(),
        ));
    };

    for annotation in annotations {
        match annotation {
            Annotation::Arrow {
                start,
                end,
                color,
                stroke_width,
            } => draw_arrow(pixmap, *start, *end, *color, *stroke_width),
            Annotation::Highlight {
                points,
                color,
                stroke_width,
            } => draw_highlight(pixmap, points, *color, *stroke_width),
            Annotation::Text {
                position,
                content,
                color,
                font_size,
                rotation_radians,
            } => draw_text(
                pixmap,
                font,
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
            } => draw_rect_shape(pixmap, *rect, *color, *stroke_width, *filled),
            Annotation::Ellipse {
                rect,
                color,
                stroke_width,
                filled,
            } => draw_ellipse_shape(pixmap, *rect, *color, *stroke_width, *filled),
            Annotation::Callout {
                anchor,
                head,
                content,
                color,
                font_size,
            } => draw_callout(pixmap, font, *anchor, *head, content, *color, *font_size),
            Annotation::Blur { .. } | Annotation::Spotlight { .. } => {}
        }
    }

    Ok(())
}

/// Encode an RGBA image as PNG or JPEG bytes.
pub fn encode_image(image: &RgbaImage, format: ExportFormat) -> Result<Vec<u8>, RenderError> {
    let (width, height) = image.dimensions();
    if width == 0 || height == 0 {
        return Err(RenderError::InvalidDimensions { width, height });
    }

    let mut bytes = Vec::new();
    match format {
        ExportFormat::Png => {
            image::codecs::png::PngEncoder::new(&mut bytes)
                .write_image(image.as_raw(), width, height, ExtendedColorType::Rgba8)
                .map_err(|err| RenderError::Encode(err.to_string()))?;
        }
        ExportFormat::Jpeg { quality } => {
            let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
            for pixel in image.pixels() {
                let alpha = u32::from(pixel[3]);
                let inverse = 255 - alpha;
                for channel in 0..3 {
                    let blended = (u32::from(pixel[channel]) * alpha + 255 * inverse + 127) / 255;
                    rgb.push(blended as u8);
                }
            }
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality.clamp(1, 100))
                .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(|err| RenderError::Encode(err.to_string()))?;
        }
    }

    Ok(bytes)
}

fn copy_premultiplied(image: &RgbaImage, pixmap: &mut Pixmap) {
    let (targets, _) = pixmap.data_mut().as_chunks_mut::<4>();
    let (sources, _) = image.as_raw().as_chunks::<4>();
    for (target, source) in targets.iter_mut().zip(sources) {
        let alpha = u32::from(source[3]);
        target[0] = ((u32::from(source[0]) * alpha + 127) / 255) as u8;
        target[1] = ((u32::from(source[1]) * alpha + 127) / 255) as u8;
        target[2] = ((u32::from(source[2]) * alpha + 127) / 255) as u8;
        target[3] = source[3];
    }
}

fn unpremultiply(pixmap: &Pixmap) -> RgbaImage {
    let mut image = RgbaImage::new(pixmap.width(), pixmap.height());
    let (targets, _) = image.as_mut().as_chunks_mut::<4>();
    let (sources, _) = pixmap.data().as_chunks::<4>();
    for (target, source) in targets.iter_mut().zip(sources) {
        let alpha = u32::from(source[3]);
        if alpha == 0 {
            *target = [0; 4];
            continue;
        }
        for channel in 0..3 {
            let value = (u32::from(source[channel]) * 255 + alpha / 2) / alpha;
            target[channel] = value.min(255) as u8;
        }
        target[3] = source[3];
    }
    image
}

fn paint_for(color: [u8; 4]) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
    paint.anti_alias = true;
    paint
}

fn stroke_for(width: f32) -> Stroke {
    Stroke {
        width: ink_stroke_width(width),
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    }
}

/// One closed path through the seven points of an arrow polygon.
fn arrow_path(geometry: &ArrowGeometry) -> Option<tiny_skia::Path> {
    let [first, rest @ ..] = geometry.points;
    let mut builder = PathBuilder::new();
    builder.move_to(first[0], first[1]);
    for point in rest {
        builder.line_to(point[0], point[1]);
    }
    builder.close();
    builder.finish()
}

/// Fill the arrow polygon, then stroke its outline, in one color.
fn draw_arrow_pass(
    pixmap: &mut Pixmap,
    path: &tiny_skia::Path,
    color: [u8; 4],
    outline_width: f32,
) {
    let paint = paint_for(color);
    pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
    let stroke = stroke_for(outline_width);
    pixmap.stroke_path(path, &paint, &stroke, Transform::identity(), None);
}

fn draw_arrow(
    pixmap: &mut Pixmap,
    start: [f32; 2],
    end: [f32; 2],
    color: [u8; 4],
    stroke_width: f32,
) {
    let Some(geometry) = compute_arrow_geometry(start, end, stroke_width) else {
        return;
    };
    let Some(path) = arrow_path(&geometry) else {
        return;
    };

    draw_arrow_pass(
        pixmap,
        &path,
        contrast_edge(color),
        arrow_edge_pass_width(stroke_width),
    );
    draw_arrow_pass(pixmap, &path, color, ARROW_OUTLINE_WIDTH);
}

fn draw_highlight(pixmap: &mut Pixmap, points: &[[f32; 2]], color: [u8; 4], stroke_width: f32) {
    let Some(first) = points.first() else {
        return;
    };

    let mut builder = PathBuilder::new();
    builder.move_to(first[0], first[1]);
    if points.len() == 1 {
        builder.line_to(first[0], first[1]);
    }
    for point in &points[1..] {
        builder.line_to(point[0], point[1]);
    }

    let Some(path) = builder.finish() else {
        return;
    };

    let paint = paint_for([color[0], color[1], color[2], HIGHLIGHT_ALPHA]);
    let stroke = stroke_for(stroke_width);
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn draw_rect_shape(
    pixmap: &mut Pixmap,
    rect: AnnotationRect,
    color: [u8; 4],
    stroke_width: f32,
    filled: bool,
) {
    let Some(path) = closed_path(&rect.corners()) else {
        return;
    };
    draw_shape_pass(pixmap, &path, color, stroke_width, filled);
}

fn draw_ellipse_shape(
    pixmap: &mut Pixmap,
    rect: AnnotationRect,
    color: [u8; 4],
    stroke_width: f32,
    filled: bool,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let contour = ellipse_contour(rect.centre(), [rect.width() * 0.5, rect.height() * 0.5]);
    let Some(path) = closed_path(&contour) else {
        return;
    };
    draw_shape_pass(pixmap, &path, color, stroke_width, filled);
}

/// One closed path through `points`.
fn closed_path(points: &[[f32; 2]]) -> Option<tiny_skia::Path> {
    let [first, rest @ ..] = points else {
        return None;
    };
    let mut builder = PathBuilder::new();
    builder.move_to(first[0], first[1]);
    for point in rest {
        builder.line_to(point[0], point[1]);
    }
    builder.close();
    builder.finish()
}

/// Fill a shape's interior when asked, then stroke its contour in the same ink.
fn draw_shape_pass(
    pixmap: &mut Pixmap,
    path: &tiny_skia::Path,
    color: [u8; 4],
    stroke_width: f32,
    filled: bool,
) {
    let paint = paint_for(color);
    if filled {
        pixmap.fill_path(path, &paint, FillRule::Winding, Transform::identity(), None);
    }
    pixmap.stroke_path(
        path,
        &paint,
        &stroke_for(stroke_width),
        Transform::identity(),
        None,
    );
}

fn draw_callout(
    pixmap: &mut Pixmap,
    font: &FontArc,
    anchor: [f32; 2],
    head: [f32; 2],
    content: &str,
    color: [u8; 4],
    font_size: f32,
) {
    let Some(geometry) = callout_geometry(anchor, head, content, font_size) else {
        return;
    };
    if let Some(arrow) = geometry.arrow.as_ref()
        && let Some(path) = arrow_path(arrow)
    {
        let width = callout_stroke_width(font_size);
        draw_arrow_pass(
            pixmap,
            &path,
            contrast_edge(color),
            arrow_edge_pass_width(width),
        );
        draw_arrow_pass(pixmap, &path, color, ARROW_OUTLINE_WIDTH);
    }
    draw_text_layout(
        pixmap,
        font,
        geometry.position,
        &geometry.layout,
        color,
        font_size,
        0.0,
    );
}

fn draw_text(
    pixmap: &mut Pixmap,
    font: &FontArc,
    position: [f32; 2],
    content: &str,
    color: [u8; 4],
    font_size: f32,
    rotation_radians: f32,
) {
    let layout = layout_with_font(font, content, font_size);
    draw_text_layout(
        pixmap,
        font,
        position,
        &layout,
        color,
        font_size,
        rotation_radians,
    );
}

/// Draw one laid-out label, reusing the layout the caller measured.
fn draw_text_layout(
    pixmap: &mut Pixmap,
    font: &FontArc,
    position: [f32; 2],
    layout: &TextLayout,
    color: [u8; 4],
    font_size: f32,
    rotation_radians: f32,
) {
    let Some(path) = text_path(font, position, layout) else {
        return;
    };
    let transform = text_transform(layout, position, rotation_radians);

    let edge_paint = paint_for(contrast_edge(color));
    let edge_stroke = stroke_for(text_edge_width(font_size.max(1.0)));
    pixmap.stroke_path(&path, &edge_paint, &edge_stroke, transform, None);

    let ink_paint = paint_for(color);
    pixmap.fill_path(&path, &ink_paint, FillRule::Winding, transform, None);
}

/// Image-space rotation of a layout about its own pivot, shared by export and
/// bounds.
fn text_transform(layout: &TextLayout, position: [f32; 2], rotation_radians: f32) -> Transform {
    let centre = layout.bounds.pivot_at(position);
    Transform::from_rotate_at(rotation_radians.to_degrees(), centre[0], centre[1])
}

/// Build one outline path for a whole string, in image pixels.
fn text_path(font: &FontArc, position: [f32; 2], layout: &TextLayout) -> Option<tiny_skia::Path> {
    let scaled = font.as_scaled(PxScale::from(layout.font_size.max(1.0)));
    let mut builder = PathBuilder::new();
    // End of the contour still being built, so a glyph's contours stay separate.
    let mut pen: Option<[f32; 2]> = None;
    // Open a new contour unless this curve starts where the previous one ended.
    let begin_contour = |builder: &mut PathBuilder, pen: &mut Option<[f32; 2]>, start: [f32; 2]| {
        if *pen != Some(start) {
            if pen.is_some() {
                builder.close();
            }
            builder.move_to(start[0], start[1]);
        }
    };

    for glyph in &layout.glyphs {
        let Some(glyph_id) = glyph.glyph_id else {
            continue;
        };
        let Some(outline) = font.outline(glyph_id) else {
            continue;
        };
        let caret = point(
            position[0] + glyph.x,
            position[1] + layout.baseline(glyph.line),
        );
        let map = |vertex: ab_glyph::Point| {
            [
                caret.x + vertex.x * scaled.h_scale_factor(),
                caret.y - vertex.y * scaled.v_scale_factor(),
            ]
        };

        for curve in &outline.curves {
            match curve {
                ab_glyph::OutlineCurve::Line(start, end) => {
                    let start = map(*start);
                    let end = map(*end);
                    begin_contour(&mut builder, &mut pen, start);
                    if start != end {
                        builder.line_to(end[0], end[1]);
                    }
                    pen = Some(end);
                }
                ab_glyph::OutlineCurve::Quad(start, control, end) => {
                    let start = map(*start);
                    let control = map(*control);
                    let end = map(*end);
                    begin_contour(&mut builder, &mut pen, start);
                    builder.quad_to(control[0], control[1], end[0], end[1]);
                    pen = Some(end);
                }
                ab_glyph::OutlineCurve::Cubic(start, first, second, end) => {
                    let start = map(*start);
                    let first = map(*first);
                    let second = map(*second);
                    let end = map(*end);
                    begin_contour(&mut builder, &mut pen, start);
                    builder.cubic_to(first[0], first[1], second[0], second[1], end[0], end[1]);
                    pen = Some(end);
                }
            }
        }

        if pen.is_some() {
            builder.close();
            pen = None;
        }
    }

    builder.finish()
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
