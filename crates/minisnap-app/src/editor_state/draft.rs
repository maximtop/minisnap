use minisnap_core::document::{Annotation, AnnotationRect, EditCommand, effect_ordinal};
use minisnap_core::render::{TextLayout, arrow_is_drawable};

use super::crop::CropDrag;
use super::tools::ToolKind;
use super::viewport::pan_after_growth;
use super::{CropDraft, EditorState};

/// Modifier keys latched when a canvas gesture starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawModifiers {
    /// Fills a shape.
    pub command: bool,
    /// Turns a rectangle draw into a spotlight.
    pub option: bool,
}

/// One corner of an axis-aligned rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    /// The corner diagonally opposite this one.
    pub fn opposite(self) -> Self {
        match self {
            Self::TopLeft => Self::BottomRight,
            Self::TopRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopRight,
            Self::BottomRight => Self::TopLeft,
        }
    }

    /// Image-space point of this corner of `rect`.
    pub fn point(self, rect: AnnotationRect) -> [f32; 2] {
        let corners = rect.corners();
        match self {
            Self::TopLeft => corners[0],
            Self::TopRight => corners[1],
            Self::BottomRight => corners[2],
            Self::BottomLeft => corners[3],
        }
    }

    /// The corner whose handle a point hits, nearest first.
    pub(super) fn hit(rect: AnnotationRect, point: [f32; 2], tolerance: f32) -> Option<Self> {
        [
            Self::TopLeft,
            Self::TopRight,
            Self::BottomLeft,
            Self::BottomRight,
        ]
        .into_iter()
        .filter_map(|corner| {
            let distance = point_distance(point, corner.point(rect));
            (distance <= tolerance).then_some((corner, distance))
        })
        .min_by(|left, right| left.1.total_cmp(&right.1))
        .map(|(corner, _)| corner)
    }
}

/// Where an inline text field places its label.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TextPlacement {
    /// A free text label with its own rotation.
    Label {
        /// Unrotated top-left corner.
        position: [f32; 2],
        rotation_radians: f32,
    },
    /// Text centred on `anchor`, with an arrow to `head`.
    Callout { anchor: [f32; 2], head: [f32; 2] },
}

impl TextPlacement {
    /// Unrotated top-left of the label for a laid-out box.
    pub fn top_left(self, layout: &TextLayout) -> [f32; 2] {
        match self {
            Self::Label { position, .. } => position,
            Self::Callout { anchor, .. } => [
                anchor[0] - layout.bounds.centre[0],
                anchor[1] - layout.bounds.centre[1],
            ],
        }
    }

    /// Clockwise rotation of the label around its box centre.
    pub fn rotation_radians(self) -> f32 {
        match self {
            Self::Label {
                rotation_radians, ..
            } => rotation_radians,
            Self::Callout { .. } => 0.0,
        }
    }

    /// The callout anchor and head, when this placement is a callout.
    pub fn callout(self) -> Option<([f32; 2], [f32; 2])> {
        match self {
            Self::Callout { anchor, head } => Some((anchor, head)),
            Self::Label { .. } => None,
        }
    }
}

/// A rectangle, ellipse, or blur being dragged across the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoxDraft {
    /// Tool that draws the box.
    pub tool: ToolKind,
    /// Image-space point where the press landed.
    pub press: [f32; 2],
    /// Live box under the pointer.
    pub rect: AnnotationRect,
    /// Fill and spotlight modifiers latched at the press.
    pub modifiers: DrawModifiers,
}

/// A text-with-arrow being dragged across the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalloutDraft {
    /// Text centre, or the moving point when `command` is set.
    pub anchor: [f32; 2],
    /// Arrow tip, or the fixed point when `command` is set.
    pub head: [f32; 2],
    /// Image-space point where the press landed.
    pub press: [f32; 2],
    /// Whether the press fixed the arrowhead and the text follows the pointer.
    pub command: bool,
}

/// An arrow being dragged across the canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct ArrowDraft {
    pub start: [f32; 2],
    pub end: [f32; 2],
}

/// A highlight stroke being drawn across the canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct HighlightDraft {
    pub points: Vec<[f32; 2]>,
}

/// Original of a committed text label being edited in place.
#[derive(Debug, Clone, PartialEq)]
pub struct TextEdit {
    pub index: usize,
    pub placement: TextPlacement,
    pub content: String,
    pub color: [u8; 4],
    pub font_size: f32,
}

impl TextEdit {
    fn annotation(&self, content: String) -> Annotation {
        match self.placement {
            TextPlacement::Label {
                position,
                rotation_radians,
            } => Annotation::Text {
                position,
                content,
                color: self.color,
                font_size: self.font_size,
                rotation_radians,
            },
            TextPlacement::Callout { anchor, head } => Annotation::Callout {
                anchor,
                head,
                content,
                color: self.color,
                font_size: self.font_size,
            },
        }
    }
}

/// A text label being typed on the canvas.
#[derive(Debug, Clone, PartialEq)]
pub struct TextDraft {
    pub placement: TextPlacement,
    pub content: String,
    /// Original of an existing label being edited, if any.
    pub editing: Option<TextEdit>,
    /// Whether the inline field must drop the previous draft's edit state.
    pub field_needs_reset: bool,
}

impl TextDraft {
    /// Unrotated top-left of the live label for a laid-out box.
    pub fn top_left(&self, layout: &TextLayout) -> [f32; 2] {
        self.placement.top_left(layout)
    }

    /// Clockwise rotation of the live label.
    pub fn rotation_radians(&self) -> f32 {
        self.placement.rotation_radians()
    }

    /// The draft's anchor and head when it is a callout.
    pub fn callout(&self) -> Option<([f32; 2], [f32; 2])> {
        self.placement.callout()
    }
}

/// Part of a selected annotation that a drag moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    /// The whole annotation moves with the pointer.
    Body,
    /// The arrow tail follows the pointer.
    ArrowStart,
    /// The arrow tip follows the pointer.
    ArrowEnd,
    /// The selected text label turns around its box centre.
    TextRotate,
    /// A corner handle of a rectangle, ellipse, blur, or spotlight.
    Corner(Corner),
    /// The arrowhead of a selected text-with-arrow annotation.
    CalloutHead,
}

/// Part of a selected image layer that a drag moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerGrip {
    /// The whole layer moves with the pointer.
    Body,
    /// A corner handle scales the layer proportionally.
    Corner(Corner),
}

/// In-progress annotation or crop interaction.
#[derive(Debug, Clone, PartialEq)]
pub enum ActiveDraft {
    /// An arrow being drawn.
    Arrow(ArrowDraft),
    /// A highlight stroke being drawn.
    Highlight(HighlightDraft),
    /// A rectangle, ellipse, or blur being drawn.
    BoxDraw(BoxDraft),
    /// A text-with-arrow being drawn.
    CalloutDraw(CalloutDraft),
    /// A text label being typed.
    Text(TextDraft),
    /// A crop selection and, while the pointer is down, its gesture.
    Crop {
        draft: CropDraft,
        drag: Option<CropDrag>,
    },
    /// A selected annotation being moved, with its committed original.
    AnnotationDrag {
        /// Index of the annotation being moved.
        index: usize,
        /// Committed annotation the preview started from.
        original: Annotation,
        /// Live replacement painted in place of the committed annotation.
        preview: Annotation,
        /// Part of the annotation that follows the pointer.
        grip: Grip,
        /// Image-space point where the drag started.
        anchor: [f32; 2],
        /// Whether the pointer has moved past egui's click distance.
        travelled: bool,
    },
    /// A selected annotation previewing a new size.
    SizeEdit {
        /// Index of the annotation being restyled.
        index: usize,
        /// Committed annotation the preview started from.
        original: Annotation,
        /// Live replacement painted in place of the committed annotation.
        preview: Annotation,
    },
    /// A selected image layer being moved or proportionally resized.
    LayerDrag {
        /// Identity of the layer being edited.
        id: crate::editor_state::LayerId,
        /// Committed rectangle the preview started from.
        original: AnnotationRect,
        /// Live rectangle painted in place of the committed layer.
        preview: AnnotationRect,
        /// Part of the layer that follows the pointer.
        grip: LayerGrip,
        /// Image-space point where the drag started.
        anchor: [f32; 2],
        /// Whether the pointer has moved past egui's click distance.
        travelled: bool,
    },
}

impl ActiveDraft {
    /// Whether this is a pointer-driven shape draw: arrow, highlight, box, or
    /// callout.
    ///
    /// A text field and a finished crop selection are not shape draws: they
    /// survive a release.
    pub fn is_shape_draft(&self) -> bool {
        matches!(
            self,
            Self::Arrow(_) | Self::Highlight(_) | Self::BoxDraw(_) | Self::CalloutDraw(_)
        )
    }
}

/// Pointer gesture state for one editor window.
#[derive(Default)]
pub(crate) struct CanvasGestures {
    suppressed_gesture: bool,
    dismissed_click: Option<DismissedClick>,
    stale_size_slider: bool,
    shape_press: Option<ShapePress>,
    annotation_press: Option<AnnotationPress>,
    layer_press: Option<LayerPress>,
    inline_drag: Option<InlinePointerDrag>,
    inline_press: bool,
}

/// How an overlay dismissal affects subsequent clicks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DismissedClick {
    /// The press that dismissed the overlay is the most recent press.
    Pressing,
    /// Skip the double click that includes the dismissal.
    IgnoreDoubleClick,
    /// Wait for the press that can complete the expected triple click.
    NextTripleIsDouble,
    /// Treat the expected triple click as a double click on the label.
    TripleIsDouble,
}

/// The primary press that owns a shape gesture.
#[derive(Clone, Copy, Default)]
pub(crate) struct ShapePress {
    /// The press position in screen points.
    pub(crate) screen: [f32; 2],
    /// The press position in image pixels.
    pub(crate) image: [f32; 2],
    /// The tool selected when the press arrived.
    pub(crate) tool: ToolKind,
    /// The press time used to detect a long hold.
    pub(crate) time: f64,
    /// Whether this press already started its shape draft.
    pub(crate) started: bool,
    /// The Command and Option modifiers from the press.
    pub(crate) modifiers: DrawModifiers,
}

/// The primary press that armed an annotation drag.
#[derive(Clone, Copy)]
pub(crate) struct AnnotationPress {
    /// The press position in screen points.
    pub(crate) screen: [f32; 2],
    /// Whether the pointer has moved past the click distance.
    pub(crate) travelled: bool,
}

/// The primary press that armed an image layer drag.
#[derive(Clone, Copy)]
pub(crate) struct LayerPress {
    /// The press position in screen points.
    pub(crate) screen: [f32; 2],
    /// Whether the pointer has moved past the click distance.
    pub(crate) travelled: bool,
}

/// Anchor of an inline label selection drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct InlinePointerDrag {
    /// The anchor as a source character index.
    pub(crate) anchor: usize,
}

impl CanvasGestures {
    /// Ignore canvas and slider input until the primary button is released.
    pub(crate) fn suppress_gesture_until_release(&mut self) {
        self.suppressed_gesture = true;
    }

    /// Whether a cancelled gesture still owns the pointer.
    pub(crate) fn gesture_suppressed(&self) -> bool {
        self.suppressed_gesture
    }

    fn clear_gesture_suppression(&mut self) {
        self.suppressed_gesture = false;
    }

    /// Stop ignoring the pointer once the primary button is up.
    pub(crate) fn refresh_gesture_suppression(&mut self, primary_down: bool) {
        if !primary_down {
            self.clear_gesture_suppression();
        }
    }

    /// Remember that the current press dismissed an overlay.
    pub(crate) fn mark_click_dismissed(&mut self) {
        self.dismissed_click = Some(DismissedClick::Pressing);
    }

    fn clear_dismissed_click(&mut self) {
        self.dismissed_click = None;
    }

    /// Advance the dismissal phase on a new primary press.
    pub(crate) fn advance_dismissed_click(&mut self) {
        match self.dismissed_click {
            Some(DismissedClick::Pressing) => {
                self.dismissed_click = Some(DismissedClick::IgnoreDoubleClick);
            }
            Some(DismissedClick::NextTripleIsDouble) => {
                self.dismissed_click = Some(DismissedClick::TripleIsDouble);
            }
            Some(DismissedClick::IgnoreDoubleClick | DismissedClick::TripleIsDouble) => {
                self.clear_dismissed_click();
            }
            None => {}
        }
    }

    /// Skip a double click that began with an overlay dismissal.
    ///
    /// The dismissal counts as the first click. The first label click arrives
    /// as a double click and the second can arrive as a triple click.
    pub(crate) fn double_click_follows_dismissal(&mut self) -> bool {
        if self.dismissed_click == Some(DismissedClick::IgnoreDoubleClick) {
            self.dismissed_click = Some(DismissedClick::NextTripleIsDouble);
            true
        } else {
            false
        }
    }

    /// Recognize the expected triple click as the second label click.
    ///
    /// A primary release ends the final phase even if it completes no click.
    pub(crate) fn dismissed_triple_click(
        &mut self,
        has_primary_release: impl FnOnce() -> bool,
        primary_triple: impl FnOnce() -> bool,
    ) -> bool {
        if self.dismissed_click != Some(DismissedClick::TripleIsDouble) || !has_primary_release() {
            return false;
        }
        let triple = primary_triple();
        self.clear_dismissed_click();
        triple
    }

    fn mark_size_slider_stale(&mut self) {
        self.stale_size_slider = true;
    }

    /// Whether the size slider must ignore input until the next primary press.
    pub(crate) fn size_slider_stale(&self) -> bool {
        self.stale_size_slider
    }

    /// Stop ignoring the size slider after a fresh press.
    pub(crate) fn clear_stale_size_slider(&mut self) {
        self.stale_size_slider = false;
    }

    /// The primary press that owns the current shape gesture, if any.
    pub(crate) fn shape_press(&self) -> Option<ShapePress> {
        self.shape_press
    }

    /// Store or replace the primary press that owns a shape gesture.
    pub(crate) fn set_shape_press(&mut self, press: ShapePress) {
        self.shape_press = Some(press);
    }

    /// Forget the press so a later drag cannot revive the shape gesture.
    pub(crate) fn clear_shape_press(&mut self) {
        self.shape_press = None;
    }

    /// The primary press that armed the annotation drag, if any.
    pub(crate) fn annotation_press(&self) -> Option<AnnotationPress> {
        self.annotation_press
    }

    /// Arm an annotation drag at the given screen position.
    pub(crate) fn set_annotation_press(&mut self, screen: [f32; 2]) {
        self.annotation_press = Some(AnnotationPress {
            screen,
            travelled: false,
        });
    }

    /// Record the first crossing of the click distance for an armed press.
    pub(crate) fn mark_annotation_travelled(&mut self, crossed: bool) -> bool {
        if let Some(press) = &mut self.annotation_press
            && crossed
            && !press.travelled
        {
            press.travelled = true;
            return true;
        }
        false
    }

    /// Forget the annotation press and its travel state.
    pub(crate) fn clear_annotation_press(&mut self) {
        self.annotation_press = None;
    }

    /// The primary press that armed an image layer drag, if any.
    pub(crate) fn layer_press(&self) -> Option<LayerPress> {
        self.layer_press
    }

    /// Arm an image layer drag at the given screen position.
    pub(crate) fn set_layer_press(&mut self, screen: [f32; 2]) {
        self.layer_press = Some(LayerPress {
            screen,
            travelled: false,
        });
    }

    /// Record the first crossing of the click distance for an armed layer press.
    pub(crate) fn mark_layer_travelled(&mut self, crossed: bool) -> bool {
        if let Some(press) = &mut self.layer_press
            && crossed
            && !press.travelled
        {
            press.travelled = true;
            return true;
        }
        false
    }

    /// Forget the layer press and its travel state.
    pub(crate) fn clear_layer_press(&mut self) {
        self.layer_press = None;
    }

    /// The anchor of a live inline label drag, if any.
    pub(crate) fn inline_drag(&self) -> Option<InlinePointerDrag> {
        self.inline_drag
    }

    /// Store the selection anchor for an inline label drag.
    pub(crate) fn set_inline_drag(&mut self, drag: InlinePointerDrag) {
        self.inline_drag = Some(drag);
    }

    /// Forget the inline label drag anchor.
    pub(crate) fn clear_inline_drag(&mut self) {
        self.inline_drag = None;
    }

    /// Record a press inside the inline label.
    pub(crate) fn mark_inline_press(&mut self) {
        self.inline_press = true;
    }

    /// Whether the inline label received a press for this frame.
    pub(crate) fn inline_press_active(&self) -> bool {
        self.inline_press
    }

    /// Clear the press inside the inline label.
    pub(crate) fn clear_inline_press(&mut self) {
        self.inline_press = false;
    }

    pub(super) fn interrupt(&mut self) {
        self.clear_inline_drag();
        self.clear_inline_press();
        self.clear_shape_press();
        self.clear_annotation_press();
        self.clear_layer_press();
        self.clear_gesture_suppression();
        // The widget still sees the interrupted press on its click target.
        self.mark_size_slider_stale();
    }
}

impl EditorState {
    /// Lock a highlight end point to the dominant axis while `Shift` is held.
    pub fn snap_highlight_point(anchor: [f32; 2], current: [f32; 2], shift_held: bool) -> [f32; 2] {
        if !shift_held {
            return current;
        }

        let delta = [current[0] - anchor[0], current[1] - anchor[1]];
        if delta[0].abs() >= delta[1].abs() {
            [current[0], anchor[1]]
        } else {
            [anchor[0], current[1]]
        }
    }

    /// Turn the in-progress shape draft into a document annotation.
    ///
    /// A text-with-arrow draft instead opens the inline field, so its text can
    /// be typed before anything is committed.
    pub fn commit_shape_draft(&mut self) -> bool {
        let annotation = match self.active_draft.take() {
            Some(ActiveDraft::Arrow(draft)) => {
                if !arrow_is_drawable(draft.start, draft.end) {
                    return false;
                }
                Annotation::Arrow {
                    start: draft.start,
                    end: draft.end,
                    color: self.active_color,
                    stroke_width: self.stroke_width,
                }
            }
            Some(ActiveDraft::Highlight(draft)) => Annotation::Highlight {
                points: draft.points,
                color: self.active_color,
                stroke_width: self.highlight_width,
            },
            Some(ActiveDraft::BoxDraw(draft)) => {
                if draft.rect.is_empty() {
                    return false;
                }
                let spotlight = draft.tool == ToolKind::Rectangle && draft.modifiers.option;
                if (spotlight || draft.tool == ToolKind::Blur)
                    && !self.rect_intersects_image(draft.rect)
                {
                    return false;
                }
                match draft.tool {
                    ToolKind::Rectangle if draft.modifiers.option => {
                        Annotation::Spotlight { rect: draft.rect }
                    }
                    ToolKind::Rectangle => Annotation::Rectangle {
                        rect: draft.rect,
                        color: self.active_color,
                        stroke_width: self.rectangle_stroke_width,
                        filled: draft.modifiers.command,
                    },
                    ToolKind::Ellipse => Annotation::Ellipse {
                        rect: draft.rect,
                        color: self.active_color,
                        stroke_width: self.ellipse_stroke_width,
                        filled: draft.modifiers.command,
                    },
                    ToolKind::Blur => Annotation::Blur {
                        rect: draft.rect,
                        strength: self.blur_strength,
                    },
                    ToolKind::Select
                    | ToolKind::Arrow
                    | ToolKind::Highlight
                    | ToolKind::Text
                    | ToolKind::Callout
                    | ToolKind::Crop
                    | ToolKind::Resize => return false,
                }
            }
            Some(ActiveDraft::CalloutDraw(draft)) => {
                if point_distance(draft.anchor, draft.head) <= f32::EPSILON {
                    return false;
                }
                self.active_draft = Some(ActiveDraft::Text(TextDraft {
                    placement: TextPlacement::Callout {
                        anchor: draft.anchor,
                        head: draft.head,
                    },
                    content: String::new(),
                    editing: None,
                    field_needs_reset: true,
                }));
                return false;
            }
            other => {
                self.active_draft = other;
                return false;
            }
        };

        self.commit_annotation(annotation)
    }

    /// Whether the live shape draft is a spotlight.
    pub fn drawing_spotlight(&self) -> bool {
        matches!(
            &self.active_draft,
            Some(ActiveDraft::BoxDraw(draft))
                if draft.tool == ToolKind::Rectangle && draft.modifiers.option
        )
    }

    /// Add an annotation and keep the view fixed when the document grows.
    pub fn commit_annotation(&mut self, annotation: Annotation) -> bool {
        let old = [self.document.width(), self.document.height()];
        let effect_added = annotation.is_pixel_effect();
        let previous_revision = self.texture_revision;
        match self.document.apply(EditCommand::AddAnnotation(annotation)) {
            Ok(edit) => {
                if edit.size_changed {
                    let new = [self.document.width(), self.document.height()];
                    self.pan = pan_after_growth(
                        self.pan,
                        old,
                        new,
                        edit.offset,
                        self.view_points_per_pixel(),
                    );
                    self.refresh_resize_after_size_change(old, new);
                }
                if edit.texture_changed {
                    self.texture_revision += 1;
                    if effect_added {
                        let index = self.document.annotations.len().saturating_sub(1);
                        self.set_pending_effect(
                            effect_ordinal(&self.document.annotations, index),
                            previous_revision,
                        );
                    } else {
                        self.protect_pending_effect();
                    }
                }
                true
            }
            Err(err) => {
                self.set_status(err.to_string(), true);
                false
            }
        }
    }

    /// Turn the in-progress text draft into a document annotation.
    ///
    /// Editing an existing label keeps its style and angle. Empty content
    /// removes that label; unchanged content adds no history entry.
    pub fn commit_text(&mut self) -> bool {
        match self.active_draft.take() {
            Some(ActiveDraft::Text(draft)) => {
                let content = single_line_text(draft.content);
                if content.trim().is_empty() {
                    let Some(edit) = draft.editing else {
                        return false;
                    };
                    self.selection = None;
                    return self
                        .apply_annotation_edit(EditCommand::RemoveAnnotation { index: edit.index })
                        .is_ok();
                }

                let Some(edit) = draft.editing else {
                    let annotation = match draft.placement {
                        TextPlacement::Label { position, .. } => Annotation::Text {
                            position,
                            content,
                            color: self.active_color,
                            font_size: self.font_size,
                            rotation_radians: 0.0,
                        },
                        TextPlacement::Callout { anchor, head } => Annotation::Callout {
                            anchor,
                            head,
                            content,
                            color: self.active_color,
                            font_size: self.callout_font_size,
                        },
                    };
                    return self.commit_annotation(annotation);
                };
                if content == edit.content {
                    return false;
                }
                self.apply_annotation_edit(EditCommand::UpdateAnnotation {
                    index: edit.index,
                    annotation: edit.annotation(content),
                })
                .is_ok()
            }
            other => {
                self.active_draft = other;
                false
            }
        }
    }

    pub(super) fn commit_open_text(&mut self) {
        if matches!(self.active_draft, Some(ActiveDraft::Text(_))) {
            self.commit_text();
        }
    }

    /// Discard the in-progress annotation, text, or crop selection.
    pub fn cancel_draft(&mut self) {
        self.active_draft = None;
    }
}

/// The box of a rectangle, ellipse, blur, or spotlight.
pub(super) fn annotation_rect(annotation: &Annotation) -> Option<AnnotationRect> {
    match annotation {
        Annotation::Rectangle { rect, .. }
        | Annotation::Ellipse { rect, .. }
        | Annotation::Blur { rect, .. }
        | Annotation::Spotlight { rect } => Some(*rect),
        Annotation::Arrow { .. }
        | Annotation::Highlight { .. }
        | Annotation::Text { .. }
        | Annotation::Callout { .. } => None,
    }
}

/// The corner handle of a selected box under `point`.
pub(super) fn box_corner_grip(
    annotation: &Annotation,
    point: [f32; 2],
    tolerance: f32,
) -> Option<Grip> {
    let rect = annotation_rect(annotation)?;
    Corner::hit(rect, point, tolerance).map(Grip::Corner)
}

/// Constrain a point to a square about `fixed` while Shift is held.
///
/// The larger absolute delta wins and each drag direction keeps its sign, so the
/// moving corner may cross the fixed one. Drawing and corner resizing share it.
pub(crate) fn square_target(fixed: [f32; 2], target: [f32; 2], shift_held: bool) -> [f32; 2] {
    if !shift_held {
        return target;
    }
    let delta = [target[0] - fixed[0], target[1] - fixed[1]];
    let side = delta[0].abs().max(delta[1].abs());
    [
        fixed[0] + if delta[0] < 0.0 { -side } else { side },
        fixed[1] + if delta[1] < 0.0 { -side } else { side },
    ]
}

/// Snap the anchor-to-point vector to the nearest 45° step without changing
/// its length.
pub fn snap_to_45(anchor: [f32; 2], point: [f32; 2]) -> [f32; 2] {
    let delta = [point[0] - anchor[0], point[1] - anchor[1]];
    let length = (delta[0] * delta[0] + delta[1] * delta[1]).sqrt();
    if length <= f32::EPSILON {
        return point;
    }
    let step = std::f32::consts::FRAC_PI_4;
    let angle = (delta[1].atan2(delta[0]) / step).round() * step;
    [
        anchor[0] + length * angle.cos(),
        anchor[1] + length * angle.sin(),
    ]
}

fn single_line_text(content: String) -> String {
    content.replace("\r\n", " ").replace(['\r', '\n'], " ")
}

pub(super) fn point_distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    let delta = [a[0] - b[0], a[1] - b[1]];
    (delta[0] * delta[0] + delta[1] * delta[1]).sqrt()
}

#[cfg(test)]
#[path = "draft_tests.rs"]
mod tests;
