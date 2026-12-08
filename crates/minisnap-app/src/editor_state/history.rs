use minisnap_core::document::HistoryStep;

use super::EditorState;
use super::draft::ActiveDraft;
use super::viewport::pan_after_growth;

impl EditorState {
    /// Undo one edit and keep the original pixels at the same screen position.
    pub fn undo(&mut self) -> bool {
        self.commit_open_text();
        self.clear_selection();
        let old = [self.document.width(), self.document.height()];
        let previous_layers = self.document.layers().len();
        let step = self.document.undo();
        self.apply_history_step(old, previous_layers, step)
    }

    /// Redo one edit and keep the original pixels at the same screen position.
    pub fn redo(&mut self) -> bool {
        self.commit_open_text();
        self.clear_selection();
        let old = [self.document.width(), self.document.height()];
        let previous_layers = self.document.layers().len();
        let step = self.document.redo();
        self.apply_history_step(old, previous_layers, step)
    }

    fn apply_history_step(
        &mut self,
        old: [u32; 2],
        previous_layers: usize,
        step: HistoryStep,
    ) -> bool {
        if step == HistoryStep::Empty {
            return false;
        }

        self.cancel_pointer_gestures();
        if step != HistoryStep::Annotations {
            // An ink-only step leaves the texture revision and its omission
            // raster valid, so a moved effect keeps its pending outline.
            self.clear_pending_effect();
        }
        let new = [self.document.width(), self.document.height()];
        let offset = match step {
            HistoryStep::Shifted { offset } => {
                self.pan =
                    pan_after_growth(self.pan, old, new, offset, self.view_points_per_pixel());
                Some(offset)
            }
            HistoryStep::Empty
            | HistoryStep::Annotations
            | HistoryStep::Effects
            | HistoryStep::Stationary => None,
        };
        self.follow_history_step(old, new, offset);
        if step != HistoryStep::Annotations {
            self.texture_revision += 1;
        }
        self.sync_layers_panel_after_layer_count_change(previous_layers);
        true
    }

    /// Cancel a pointer drag before its image coordinates go stale.
    ///
    /// Undo and redo call this because the step moves the image under the
    /// pointer, and an interrupted gesture calls it because its release was
    /// lost. Arrow, highlight, box, and callout drafts go, and a crop drag ends
    /// but keeps its selection.
    pub(super) fn cancel_pointer_gestures(&mut self) {
        if self
            .active_draft
            .as_ref()
            .is_some_and(ActiveDraft::is_shape_draft)
        {
            self.active_draft = None;
            return;
        }
        if let Some(ActiveDraft::Crop { draft, .. }) = self.active_draft {
            self.active_draft = Some(ActiveDraft::Crop { draft, drag: None });
            return;
        }
        if matches!(self.active_draft, Some(ActiveDraft::LayerDrag { .. })) {
            self.active_draft = None;
        }
    }

    /// Move or clear the crop draft and refresh the resize popover after a
    /// history step.
    fn follow_history_step(&mut self, old: [u32; 2], new: [u32; 2], offset: Option<[i32; 2]>) {
        let mut clear_crop = false;
        if let Some(ActiveDraft::Crop { draft, .. }) = self.active_draft.as_mut() {
            match offset {
                Some(shift) => {
                    draft.anchor[0] += shift[0] as f32;
                    draft.anchor[1] += shift[1] as f32;
                    draft.current[0] += shift[0] as f32;
                    draft.current[1] += shift[1] as f32;
                    clear_crop = draft.to_crop_rect(new[0], new[1]).is_none();
                }
                None if new != old => clear_crop = true,
                None => {}
            }
        }
        if clear_crop {
            self.active_draft = None;
        }

        self.refresh_resize_after_size_change(old, new);
    }

    pub(super) fn refresh_resize_after_size_change(&mut self, old: [u32; 2], new: [u32; 2]) {
        if new != old
            && let Some(popover) = self.resize_popover.as_mut()
        {
            popover.orig_width = new[0];
            popover.orig_height = new[1];
            popover.width_input = new[0].to_string();
            popover.height_input = new[1].to_string();
        }
    }
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
