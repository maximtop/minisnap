use minisnap_core::document::{EditCommand, ResizeAxis, ResizeSpec, compute_locked_resize};

use super::EditorState;
use super::draft::ActiveDraft;
use super::tools::ToolKind;

/// Numeric inputs of the resize popover.
#[derive(Debug, Clone, PartialEq)]
pub struct ResizeDraft {
    pub width_input: String,
    pub height_input: String,
    pub lock_aspect: bool,
    pub orig_width: u32,
    pub orig_height: u32,
    /// Tool the popover returns to when it closes.
    pub previous_tool: ToolKind,
}

impl ResizeDraft {
    fn new(orig_width: u32, orig_height: u32, previous_tool: ToolKind) -> Self {
        Self {
            width_input: orig_width.to_string(),
            height_input: orig_height.to_string(),
            lock_aspect: true,
            orig_width,
            orig_height,
            previous_tool,
        }
    }
}

impl EditorState {
    /// Open the resize popover from the current document dimensions.
    ///
    /// Commits a pending text label, clears the active draft of the tool being
    /// left, and remembers that tool for [`Self::close_resize_popover`]. A
    /// reselection keeps the tool the popover first returned to.
    pub fn open_resize_popover(&mut self) {
        self.clear_selection();
        if matches!(self.active_draft, Some(ActiveDraft::Text(_))) {
            self.commit_text();
        }
        self.active_draft = None;

        let previous_tool = self
            .resize_popover
            .as_ref()
            .map_or(self.active_tool, |draft| draft.previous_tool);
        self.resize_popover = Some(ResizeDraft::new(
            self.document.width(),
            self.document.height(),
            previous_tool,
        ));
        self.active_tool = ToolKind::Resize;
    }

    /// Close the resize popover and return to the tool that opened it.
    pub fn close_resize_popover(&mut self) {
        if let Some(draft) = self.resize_popover.take() {
            self.active_tool = draft.previous_tool;
        }
    }

    pub fn update_resize_width(&mut self, input: String) {
        let Some(draft) = self.resize_popover.as_mut() else {
            return;
        };
        draft.width_input = input;

        if !draft.lock_aspect {
            return;
        }

        if let Ok(value) = draft.width_input.trim().parse::<u32>() {
            let (width, height) = compute_locked_resize(
                draft.orig_width,
                draft.orig_height,
                ResizeAxis::Width,
                value,
            );
            draft.height_input = height.to_string();
            if width != value {
                draft.width_input = width.to_string();
            }
        }
    }

    pub fn update_resize_height(&mut self, input: String) {
        let Some(draft) = self.resize_popover.as_mut() else {
            return;
        };
        draft.height_input = input;

        if !draft.lock_aspect {
            return;
        }

        if let Ok(value) = draft.height_input.trim().parse::<u32>() {
            let (width, height) = compute_locked_resize(
                draft.orig_width,
                draft.orig_height,
                ResizeAxis::Height,
                value,
            );
            draft.width_input = width.to_string();
            if height != value {
                draft.height_input = height.to_string();
            }
        }
    }

    pub fn apply_resize_preset(&mut self, numerator: u32, denominator: u32) {
        let Some(draft) = self.resize_popover.as_mut() else {
            return;
        };
        let denominator = denominator.max(1);
        let target =
            (u64::from(draft.orig_width) * u64::from(numerator) / u64::from(denominator)) as u32;
        let (width, height) = compute_locked_resize(
            draft.orig_width,
            draft.orig_height,
            ResizeAxis::Width,
            target,
        );
        draft.width_input = width.to_string();
        draft.height_input = height.to_string();
    }

    /// Resize the document to the values in the popover.
    pub fn apply_resize(&mut self) -> Result<(), String> {
        self.clear_selection();
        let Some(draft) = self.resize_popover.as_ref() else {
            return Err("no resize is open".to_string());
        };

        let width = draft
            .width_input
            .trim()
            .parse::<u32>()
            .map_err(|_| "width must be a whole number".to_string())?;
        let height = draft
            .height_input
            .trim()
            .parse::<u32>()
            .map_err(|_| "height must be a whole number".to_string())?;

        self.document
            .apply(EditCommand::Resize(ResizeSpec { width, height }))
            .map_err(|err| err.to_string())?;

        self.clear_pending_effect();
        self.texture_revision += 1;
        self.close_resize_popover();
        Ok(())
    }
}

#[cfg(test)]
#[path = "resize_tests.rs"]
mod tests;
