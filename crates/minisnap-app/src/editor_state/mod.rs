mod annotation_edit;
mod crop;
mod draft;
mod history;
mod layer_edit;
mod resize;
mod status;
mod style;
mod texture;
mod tools;
mod viewport;

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use minisnap_core::config::ToolDefaults;
use minisnap_core::document::ImageDocument;
use minisnap_core::render::{ExportFormat, encode_image, flatten_document};

pub(crate) use crop::{
    CROP_HANDLE_HIT_SIZE_PT, CropDraft, CropDrag, CropHit, corner_inside_reach, crop_handle_side,
    crop_hit,
};
#[cfg(doc)]
pub(crate) use crop::{CROP_HANDLE_INSIDE_SHARE, CROP_HANDLE_SIZE_PT};
use draft::CanvasGestures;
pub(crate) use draft::{
    ActiveDraft, ArrowDraft, BoxDraft, CalloutDraft, Corner, DrawModifiers, Grip, HighlightDraft,
    InlinePointerDrag, LayerGrip, ShapePress, TextDraft, TextPlacement, snap_to_45, square_target,
};
pub(crate) use layer_edit::{MIN_LAYERS_FOR_PANEL, SelectTarget, SelectedItem};
pub(crate) use minisnap_core::document::LayerId;
use resize::ResizeDraft;
use status::NewestStatus;
pub(crate) use status::{
    EditorNotice, STATUS_SUCCESS_DURATION, UploadId, UploadStatus, VisibleStatus,
};
use texture::PendingEffect;
pub(crate) use texture::TextureKey;
pub(crate) use tools::{
    COLOR_SWATCHES, DEFAULT_BLUR_STRENGTH, TEXT_ROTATION_HANDLE_OFFSET_POINTS, ToolKind,
};
use tools::{DEFAULT_FONT_SIZE, DEFAULT_HIGHLIGHT_WIDTH, DEFAULT_STROKE_WIDTH};
pub(crate) use viewport::{ViewportTransform, scroll_pan};

/// Process-unique identity of one open editor window.
///
/// macOS may reuse a `WindowId` after a window closes, so a worker result also
/// carries the editor instance it belongs to and is dropped when that instance
/// is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct EditorInstanceId(u64);

impl EditorInstanceId {
    /// Allocate the next unused editor identity.
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// The document available to reopen for the current app session.
#[derive(Default)]
pub(crate) struct LastImage {
    document: Option<ImageDocument>,
}

impl LastImage {
    /// Replace the previous document with the one that just closed.
    pub(crate) fn remember(&mut self, document: ImageDocument) {
        self.document = Some(document);
    }

    /// Whether an editor document can be reopened.
    pub(crate) fn is_available(&self) -> bool {
        self.document.is_some()
    }

    /// Hand the document to an editor and keep it if the open returns it.
    pub(crate) fn reopen(&mut self, open: impl FnOnce(ImageDocument) -> Option<ImageDocument>) {
        if let Some(document) = self.document.take() {
            self.document = open(document);
        }
    }
}

#[derive(Default)]
struct ExplicitToolChoices {
    stroke_width: bool,
    rectangle_stroke_width: bool,
    ellipse_stroke_width: bool,
    font_size: bool,
    callout_font_size: bool,
    blur_strength: bool,
    active_color: bool,
}

/// Everything one editor window needs to draw and edit its image.
pub struct EditorState {
    pub document: ImageDocument,
    /// Identity a background paste must match to reach this editor.
    instance_id: EditorInstanceId,
    pub active_tool: ToolKind,
    pub active_color: [u8; 4],
    pub stroke_width: f32,
    pub highlight_width: f32,
    pub font_size: f32,
    /// Default stroke width of new rectangles.
    pub rectangle_stroke_width: f32,
    /// Default stroke width of new ellipses.
    pub ellipse_stroke_width: f32,
    /// Default font size of new text-with-arrow annotations.
    pub callout_font_size: f32,
    /// Default gaussian sigma of new blurs.
    pub blur_strength: f32,
    last_tool_defaults: ToolDefaults,
    explicit_tool_choices: ExplicitToolChoices,
    pub zoom: f32,
    pub pan: [f32; 2],
    /// The shape draw, crop, annotation drag, size preview, or text draft in progress.
    /// The pointer presses that lead to the edit live in `gestures`.
    pub active_draft: Option<ActiveDraft>,
    /// Pointer gesture state for this editor.
    pub(crate) gestures: CanvasGestures,
    /// The selected annotation or image layer.
    pub selection: Option<SelectedItem>,
    /// Whether the right-side `Layers` panel is open.
    pub layers_panel_open: bool,
    /// Size of the canvas the editor drew last, in points.
    last_canvas_size: [f32; 2],
    pub resize_popover: Option<ResizeDraft>,
    /// Progress, copied link, or failure of the last upload.
    pub upload_status: Option<UploadStatus>,
    /// A message about work that is not an upload.
    pub notice: Option<EditorNotice>,
    #[cfg(feature = "gdrive")]
    pub gdrive_public_link: bool,
    newest_status: NewestStatus,
    texture_revision: u64,
    /// Pixel effect whose committed raster is still pending after an edit.
    pending_effect: Option<PendingEffect>,
    window_scale_factor: f32,
    /// Whether the first frame with a canvas still has to choose the open zoom.
    initial_zoom_pending: bool,
}

impl EditorState {
    /// Open a document with the remembered styles and Arrow selected.
    pub fn new(document: ImageDocument, defaults: ToolDefaults) -> Self {
        let layers_panel_open = document.layers().len() >= MIN_LAYERS_FOR_PANEL;
        let last_canvas_size = [document.width() as f32, document.height() as f32];
        let mut state = Self {
            document,
            instance_id: EditorInstanceId::next(),
            active_tool: ToolKind::default(),
            active_color: defaults.active_color.unwrap_or(COLOR_SWATCHES[0].1),
            stroke_width: defaults.stroke_width.unwrap_or(DEFAULT_STROKE_WIDTH),
            highlight_width: defaults.highlight_width.unwrap_or(DEFAULT_HIGHLIGHT_WIDTH),
            font_size: defaults.font_size.unwrap_or(DEFAULT_FONT_SIZE),
            rectangle_stroke_width: defaults
                .rectangle_stroke_width
                .unwrap_or(DEFAULT_STROKE_WIDTH),
            ellipse_stroke_width: defaults
                .ellipse_stroke_width
                .unwrap_or(DEFAULT_STROKE_WIDTH),
            callout_font_size: defaults.callout_font_size.unwrap_or(DEFAULT_FONT_SIZE),
            blur_strength: defaults.blur_strength.unwrap_or(DEFAULT_BLUR_STRENGTH),
            last_tool_defaults: ToolDefaults::default(),
            explicit_tool_choices: ExplicitToolChoices::default(),
            zoom: 1.0,
            pan: [0.0, 0.0],
            active_draft: None,
            gestures: CanvasGestures::default(),
            selection: None,
            layers_panel_open,
            last_canvas_size,
            resize_popover: None,
            upload_status: None,
            notice: None,
            #[cfg(feature = "gdrive")]
            gdrive_public_link: false,
            newest_status: NewestStatus::Notice,
            texture_revision: 0,
            pending_effect: None,
            window_scale_factor: 1.0,
            initial_zoom_pending: true,
        };
        state.last_tool_defaults = state.tool_defaults();
        state
    }

    fn tool_defaults(&self) -> ToolDefaults {
        ToolDefaults {
            stroke_width: Some(self.stroke_width),
            rectangle_stroke_width: Some(self.rectangle_stroke_width),
            ellipse_stroke_width: Some(self.ellipse_stroke_width),
            highlight_width: Some(self.highlight_width),
            font_size: Some(self.font_size),
            callout_font_size: Some(self.callout_font_size),
            blur_strength: Some(self.blur_strength),
            active_color: Some(self.active_color),
        }
    }

    /// Return changes and explicit style choices since the last check.
    pub(crate) fn take_tool_default_changes(&mut self) -> ToolDefaults {
        let current = self.tool_defaults();
        let previous = std::mem::replace(&mut self.last_tool_defaults, current);
        let choices = std::mem::take(&mut self.explicit_tool_choices);
        let mut changes = current.changes_since(previous);
        changes.apply_changes(ToolDefaults {
            stroke_width: current.stroke_width.filter(|_| choices.stroke_width),
            rectangle_stroke_width: current
                .rectangle_stroke_width
                .filter(|_| choices.rectangle_stroke_width),
            ellipse_stroke_width: current
                .ellipse_stroke_width
                .filter(|_| choices.ellipse_stroke_width),
            font_size: current.font_size.filter(|_| choices.font_size),
            callout_font_size: current
                .callout_font_size
                .filter(|_| choices.callout_font_size),
            blur_strength: current.blur_strength.filter(|_| choices.blur_strength),
            active_color: current.active_color.filter(|_| choices.active_color),
            ..ToolDefaults::default()
        });
        changes
    }

    /// Set whether the next Google Drive upload should create a public link.
    #[cfg(feature = "gdrive")]
    pub fn with_gdrive_public_link(mut self, public_link: bool) -> Self {
        self.gdrive_public_link = public_link;
        self
    }

    /// Select a tool, opening or closing the resize popover as needed.
    pub fn select_tool(&mut self, tool: ToolKind) {
        self.clear_selection();
        if matches!(self.active_draft, Some(ActiveDraft::Text(_))) {
            self.commit_text();
        }

        if tool == ToolKind::Resize {
            self.open_resize_popover();
            return;
        }

        self.active_draft = None;
        if self.resize_popover.is_some() {
            self.close_resize_popover();
        }
        self.active_tool = tool;
    }

    /// Finish any inline text edit and move the document without its history.
    pub(crate) fn into_reopen_document(mut self) -> ImageDocument {
        self.commit_open_text();
        self.document.without_history()
    }

    /// Identity of this editor for background results.
    pub fn instance_id(&self) -> EditorInstanceId {
        self.instance_id
    }

    /// Whether a paste result belongs to this editor instance.
    pub fn accepts_paste(&self, instance_id: EditorInstanceId) -> bool {
        self.instance_id == instance_id
    }

    /// Index of the selected annotation, when an annotation is selected.
    pub fn selected_annotation_index(&self) -> Option<usize> {
        match self.selection {
            Some(SelectedItem::Annotation(index)) => Some(index),
            Some(SelectedItem::Layer(_)) | None => None,
        }
    }

    /// Identity of the selected image layer, when a layer is selected.
    pub fn selected_layer_id(&self) -> Option<LayerId> {
        match self.selection {
            Some(SelectedItem::Layer(id)) => Some(id),
            Some(SelectedItem::Annotation(_)) | None => None,
        }
    }
}

/// Pick the export format implied by a save path.
pub fn export_format_for_path(path: &Path) -> ExportFormat {
    let is_jpeg = path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("jpg") || extension.eq_ignore_ascii_case("jpeg")
        });

    if is_jpeg {
        ExportFormat::Jpeg { quality: 90 }
    } else {
        ExportFormat::Png
    }
}

/// Flatten and write the document to `path`.
pub fn save_document_to_path(doc: &ImageDocument, path: &Path) -> Result<(), String> {
    let flattened = flatten_document(doc).map_err(|err| err.to_string())?;
    let bytes =
        encode_image(&flattened, export_format_for_path(path)).map_err(|err| err.to_string())?;
    std::fs::write(path, bytes).map_err(|err| err.to_string())
}

#[cfg(test)]
mod test_helpers;

#[cfg(test)]
#[path = "editor_state_tests.rs"]
mod tests;
