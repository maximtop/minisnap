use minisnap_core::document::{Annotation, effect_ordinal};

use super::EditorState;
use super::draft::ActiveDraft;

/// Identity of the raster an editor texture is built from.
///
/// The revision changes with every pixel edit; `omitted_effect` names a
/// committed blur or spotlight by its ordinal among the document's pixel
/// effects while the user moves it, so the drag can draw an outline without
/// rebaking the texture per frame. An ordinal survives deleting earlier vector
/// ink, which shifts raw annotation indices without changing the effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextureKey {
    /// Document revision the pixels belong to.
    pub revision: u64,
    /// Committed effect ordinal the raster leaves out, if a drag is live.
    pub omitted_effect: Option<usize>,
}

/// Committed effect whose new raster is still on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PendingEffect {
    /// Ordinal of the effect among the document's pixel effects.
    ordinal: usize,
    /// Revision the omission raster was built from.
    previous_revision: u64,
}

impl EditorState {
    /// Identity of the raster the canvas shows: its revision and the effect a
    /// live drag leaves out.
    pub fn texture_key(&self) -> TextureKey {
        TextureKey {
            revision: self.texture_revision,
            omitted_effect: self.omitted_effect(),
        }
    }

    /// Committed effect a live move, resize, or strength edit leaves out of the
    /// raster so the canvas can draw it as a vector outline.
    ///
    /// The identity is the effect ordinal, not the raw annotation index: deleting
    /// earlier vector ink shifts raw indices but leaves the effect sequence
    /// alone. An armed drag that has not travelled yet is still a selection
    /// click, so it leaves the raster untouched.
    fn omitted_effect(&self) -> Option<usize> {
        match &self.active_draft {
            Some(ActiveDraft::AnnotationDrag {
                index,
                original,
                travelled: true,
                ..
            }) if original.is_pixel_effect() => effect_ordinal(&self.document.annotations, *index),
            Some(ActiveDraft::SizeEdit {
                index,
                original: Annotation::Blur { .. },
                ..
            }) => effect_ordinal(&self.document.annotations, *index),
            _ => None,
        }
    }

    /// Pixel effect whose committed raster is pending after its edit.
    ///
    /// The canvas shows the omission raster and this effect's outline until the
    /// new revision reaches it, so a moved effect never appears at its old spot.
    pub fn pending_effect(&self) -> Option<usize> {
        self.pending_effect.map(|pending| pending.ordinal)
    }

    /// Revision the pending effect's omission raster was built from.
    pub fn pending_effect_revision(&self) -> Option<u64> {
        self.pending_effect.map(|pending| pending.previous_revision)
    }

    /// Whether the effect at `index` waits for its new raster.
    pub fn is_pending_effect(&self, index: usize) -> bool {
        effect_ordinal(&self.document.annotations, index) == self.pending_effect()
    }

    /// Record that a committed pixel effect waits for its new raster.
    pub(super) fn set_pending_effect(&mut self, ordinal: Option<usize>, previous_revision: u64) {
        self.pending_effect = ordinal.map(|ordinal| PendingEffect {
            ordinal,
            previous_revision,
        });
    }

    /// Clear the pending effect once its committed raster has been uploaded.
    pub(crate) fn clear_pending_effect(&mut self) {
        self.pending_effect = None;
    }

    /// Invalidate a pending effect's omission raster after another pixel edit.
    ///
    /// The old raster no longer matches the document, so the pending outline
    /// waits for the next committed upload without reusing stale pixels.
    pub(super) fn protect_pending_effect(&mut self) {
        if let Some(pending) = self.pending_effect.as_mut() {
            pending.previous_revision = u64::MAX;
        }
    }
}

#[cfg(test)]
#[path = "texture_tests.rs"]
mod tests;
