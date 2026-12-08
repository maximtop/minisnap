use minisnap_core::document::{Annotation, DocumentError, EditCommand};

use super::EditorState;
use super::draft::ActiveDraft;
use super::tools::{SizeKind, ToolKind, with_size};

impl EditorState {
    /// Apply a colour to the selection and make it the default for new ones.
    ///
    /// An unchanged colour on the selection only changes the default.
    pub fn set_color(&mut self, color: [u8; 4]) -> Result<(), DocumentError> {
        self.commit_open_text();
        if let Some(index) = self.selected_annotation_index() {
            let annotation = match self.document.annotations.get(index) {
                Some(Annotation::Arrow {
                    start,
                    end,
                    color: current,
                    stroke_width,
                }) if *current != color => Some(Annotation::Arrow {
                    start: *start,
                    end: *end,
                    color,
                    stroke_width: *stroke_width,
                }),
                Some(Annotation::Text {
                    position,
                    content,
                    color: current,
                    font_size,
                    rotation_radians,
                }) if *current != color => Some(Annotation::Text {
                    position: *position,
                    content: content.clone(),
                    color,
                    font_size: *font_size,
                    rotation_radians: *rotation_radians,
                }),
                Some(Annotation::Rectangle {
                    rect,
                    color: current,
                    stroke_width,
                    filled,
                }) if *current != color => Some(Annotation::Rectangle {
                    rect: *rect,
                    color,
                    stroke_width: *stroke_width,
                    filled: *filled,
                }),
                Some(Annotation::Ellipse {
                    rect,
                    color: current,
                    stroke_width,
                    filled,
                }) if *current != color => Some(Annotation::Ellipse {
                    rect: *rect,
                    color,
                    stroke_width: *stroke_width,
                    filled: *filled,
                }),
                Some(Annotation::Callout {
                    anchor,
                    head,
                    content,
                    color: current,
                    font_size,
                }) if *current != color => Some(Annotation::Callout {
                    anchor: *anchor,
                    head: *head,
                    content: content.clone(),
                    color,
                    font_size: *font_size,
                }),
                Some(
                    Annotation::Arrow { .. }
                    | Annotation::Highlight { .. }
                    | Annotation::Text { .. }
                    | Annotation::Rectangle { .. }
                    | Annotation::Ellipse { .. }
                    | Annotation::Callout { .. }
                    | Annotation::Blur { .. }
                    | Annotation::Spotlight { .. },
                )
                | None => None,
            };

            if let Some(annotation) = annotation {
                self.apply_annotation_edit(EditCommand::UpdateAnnotation { index, annotation })?;
            }
        }

        self.active_color = color;
        self.explicit_tool_choices.active_color = true;
        Ok(())
    }

    /// Preview a stroke width on the selection, or change the default when
    /// nothing is selected.
    pub fn preview_stroke(&mut self, width: f32) {
        self.preview_size(SizeKind::Stroke, width);
    }

    /// Preview a font size on the selected text, or change the default when
    /// no text is selected.
    pub fn preview_font_size(&mut self, size: f32) {
        self.preview_size(SizeKind::Font, size);
    }

    /// Preview a blur strength on the selected blur, or change the default when
    /// no blur is selected.
    pub fn preview_strength(&mut self, strength: f32) {
        self.preview_size(SizeKind::Strength, strength);
    }

    fn preview_size(&mut self, kind: SizeKind, size: f32) {
        self.commit_open_text();
        let Some(index) = self.selected_annotation_index() else {
            self.set_default_size(kind, size);
            return;
        };
        let Some(annotation) = self.document.annotations.get(index) else {
            self.set_default_size(kind, size);
            return;
        };
        let matches_kind = matches!(
            (kind, annotation),
            (
                SizeKind::Stroke,
                Annotation::Arrow { .. }
                    | Annotation::Rectangle { .. }
                    | Annotation::Ellipse { .. }
            ) | (
                SizeKind::Font,
                Annotation::Text { .. } | Annotation::Callout { .. }
            ) | (SizeKind::Strength, Annotation::Blur { .. })
        );
        if !matches_kind {
            self.set_default_size(kind, size);
            return;
        }

        let preview = with_size(annotation, kind, size);
        match self.active_draft.as_mut() {
            Some(ActiveDraft::SizeEdit {
                index: draft_index,
                preview: draft_preview,
                ..
            }) if *draft_index == index => {
                *draft_preview = preview;
            }
            Some(ActiveDraft::AnnotationDrag { .. }) => {}
            _ => {
                self.active_draft = Some(ActiveDraft::SizeEdit {
                    index,
                    original: annotation.clone(),
                    preview,
                });
            }
        }
    }

    fn set_default_size(&mut self, kind: SizeKind, size: f32) {
        match kind {
            SizeKind::Stroke => match self.active_tool {
                ToolKind::Rectangle => self.rectangle_stroke_width = size,
                ToolKind::Ellipse => self.ellipse_stroke_width = size,
                ToolKind::Select => {}
                ToolKind::Arrow
                | ToolKind::Highlight
                | ToolKind::Text
                | ToolKind::Callout
                | ToolKind::Blur
                | ToolKind::Crop
                | ToolKind::Resize => self.stroke_width = size,
            },
            SizeKind::Font => match self.active_tool {
                ToolKind::Callout => self.callout_font_size = size,
                ToolKind::Select => {}
                ToolKind::Arrow
                | ToolKind::Rectangle
                | ToolKind::Ellipse
                | ToolKind::Highlight
                | ToolKind::Text
                | ToolKind::Blur
                | ToolKind::Crop
                | ToolKind::Resize => self.font_size = size,
            },
            SizeKind::Strength => self.blur_strength = size,
        }
    }

    pub(super) fn apply_annotation_edit(&mut self, cmd: EditCommand) -> Result<(), DocumentError> {
        self.document.apply(cmd).map(|edit| {
            if edit.texture_changed {
                self.texture_revision += 1;
            }
        })
    }
}

#[cfg(test)]
#[path = "style_tests.rs"]
mod tests;
