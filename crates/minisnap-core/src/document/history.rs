use std::sync::Arc;

use super::{Annotation, ImageDocument, ImageLayer};

#[derive(Clone)]
/// State the history restores when a step is undone or redone.
pub(super) enum UndoSnapshot {
    /// Only annotations changed; the pixel buffers are shared with the live
    /// document.
    Annotations(Vec<Annotation>),
    /// The layer stack, the canvas size, the frozen ink, or the annotations
    /// changed. `undo_offset` is the signed canvas shift the edit applied, and
    /// `refit` says whether undo and redo report it as a shifted step.
    Structural {
        layers: Vec<ImageLayer>,
        canvas_size: [u32; 2],
        undo_offset: [i32; 2],
        frozen_ink: Option<Arc<image::RgbaImage>>,
        annotations: Vec<Annotation>,
        refit: bool,
    },
}

/// What one undo or redo step changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryStep {
    /// The history was empty, so nothing changed.
    Empty,
    /// Only annotations changed; the pixel buffer and its dimensions are
    /// unchanged, so the editor keeps its texture and its view.
    Annotations,
    /// Only the pixel effects (blur, spotlight dim) changed; the raster the
    /// editor shows must be rebuilt, while the size and the view stay.
    Effects,
    /// A structural edit without a refit shift. The editor refreshes its crop
    /// draft and Resize popover when the size changed.
    Stationary,
    /// The edit moved the original pixels by this signed image offset. A
    /// right- or bottom-only growth reports `offset: [0, 0]` and still needs
    /// the view correction for its size change.
    Shifted { offset: [i32; 2] },
}

impl ImageDocument {
    /// Undo one edit and report what the step changed in the document.
    pub fn undo(&mut self) -> HistoryStep {
        let Some(previous) = self.undo_stack.pop() else {
            return HistoryStep::Empty;
        };
        let (current, step) = self.swap_snapshot(previous, true);
        self.redo_stack.push(current);
        step
    }

    /// Redo one edit and report what the step changed in the document.
    pub fn redo(&mut self) -> HistoryStep {
        let Some(next) = self.redo_stack.pop() else {
            return HistoryStep::Empty;
        };
        let (current, step) = self.swap_snapshot(next, false);
        self.undo_stack.push(current);
        step
    }

    /// Swap a snapshot with the live state and report the step the swap makes.
    fn swap_snapshot(
        &mut self,
        snapshot: UndoSnapshot,
        undoing: bool,
    ) -> (UndoSnapshot, HistoryStep) {
        match snapshot {
            UndoSnapshot::Annotations(annotations) => {
                let effects_changed =
                    effect_signature(&annotations) != effect_signature(&self.annotations);
                let current = std::mem::replace(&mut self.annotations, annotations);
                (
                    UndoSnapshot::Annotations(current),
                    if effects_changed {
                        HistoryStep::Effects
                    } else {
                        HistoryStep::Annotations
                    },
                )
            }
            UndoSnapshot::Structural {
                layers,
                canvas_size,
                undo_offset,
                frozen_ink,
                annotations,
                refit,
            } => {
                let old_size = self.canvas_size;
                let current = UndoSnapshot::Structural {
                    layers: std::mem::replace(&mut self.layers, layers),
                    canvas_size: std::mem::replace(&mut self.canvas_size, canvas_size),
                    undo_offset,
                    frozen_ink: std::mem::replace(&mut self.frozen_ink, frozen_ink),
                    annotations: std::mem::replace(&mut self.annotations, annotations),
                    refit,
                };
                let step = if refit && (old_size != self.canvas_size || undo_offset != [0, 0]) {
                    let sign = if undoing { -1 } else { 1 };
                    HistoryStep::Shifted {
                        offset: [sign * undo_offset[0], sign * undo_offset[1]],
                    }
                } else {
                    HistoryStep::Stationary
                };
                (current, step)
            }
        }
    }

    /// Record the current annotations before an annotation edit replaces them.
    pub(super) fn push_annotation_snapshot(&mut self) {
        self.undo_stack
            .push(UndoSnapshot::Annotations(self.annotations.clone()));
    }

    /// Record the current layer stack and canvas before an edit replaces them.
    pub(super) fn push_structural_snapshot(&mut self, undo_offset: [i32; 2], refit: bool) {
        self.undo_stack.push(UndoSnapshot::Structural {
            layers: self.layers.clone(),
            canvas_size: self.canvas_size,
            undo_offset,
            frozen_ink: self.frozen_ink.clone(),
            annotations: self.annotations.clone(),
            refit,
        });
    }
}

/// Whether two annotation lists carry the same ordered pixel effects.
fn effect_signature(annotations: &[Annotation]) -> Vec<Annotation> {
    annotations
        .iter()
        .filter(|annotation| annotation.is_pixel_effect())
        .cloned()
        .collect()
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
