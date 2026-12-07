use super::EditorState;

/// Smallest zoom manual zoom-in and zoom-out stop at.
pub const MIN_ZOOM: f32 = 0.10;
/// Lower bound of Fit, which guards a canvas too small to fit the image.
pub const MIN_FIT_ZOOM: f32 = 0.01;
/// Largest zoom the viewport allows.
pub const MAX_ZOOM: f32 = 8.00;

/// Mapping between image pixels and canvas points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewportTransform {
    pub origin: [f32; 2],
    pub image_size: [f32; 2],
    pub zoom: f32,
    pub scale_factor: f32,
}

impl ViewportTransform {
    /// Center the image inside the canvas and apply the pan offset.
    pub fn new(
        canvas_origin: [f32; 2],
        canvas_size: [f32; 2],
        image_dims: [u32; 2],
        zoom: f32,
        pan: [f32; 2],
        scale_factor: f32,
    ) -> Self {
        let logical_scale = Self::logical_scale_at_100_percent(scale_factor);
        let image_size = [
            image_dims[0] as f32 * logical_scale,
            image_dims[1] as f32 * logical_scale,
        ];
        let scaled = [image_size[0] * zoom, image_size[1] * zoom];

        Self {
            origin: [
                canvas_origin[0] + (canvas_size[0] - scaled[0]) * 0.5 + pan[0],
                canvas_origin[1] + (canvas_size[1] - scaled[1]) * 0.5 + pan[1],
            ],
            image_size,
            zoom,
            scale_factor,
        }
    }

    /// Logical points covered by one image pixel at 100% zoom.
    pub fn logical_scale_at_100_percent(scale_factor: f32) -> f32 {
        1.0 / scale_factor.max(f32::EPSILON)
    }

    /// Size of the image on the canvas in logical points.
    pub fn logical_image_size(&self) -> [f32; 2] {
        [
            self.image_size[0] * self.zoom,
            self.image_size[1] * self.zoom,
        ]
    }

    /// Points per image pixel at the current zoom.
    pub fn points_per_pixel(&self) -> f32 {
        Self::logical_scale_at_100_percent(self.scale_factor) * self.zoom
    }

    pub fn image_to_screen(&self, pt: [f32; 2]) -> [f32; 2] {
        let scale = self.points_per_pixel();
        [
            self.origin[0] + pt[0] * scale,
            self.origin[1] + pt[1] * scale,
        ]
    }

    pub fn screen_to_image(&self, pt: [f32; 2]) -> [f32; 2] {
        let scale = self.points_per_pixel().max(f32::EPSILON);
        [
            (pt[0] - self.origin[0]) / scale,
            (pt[1] - self.origin[1]) / scale,
        ]
    }

    /// Zoom that fits the whole image into the canvas.
    pub fn fit_zoom(image_dims: [u32; 2], canvas_size: [f32; 2], scale_factor: f32) -> f32 {
        let logical_scale = Self::logical_scale_at_100_percent(scale_factor);
        let width = (image_dims[0] as f32 * logical_scale).max(f32::EPSILON);
        let height = (image_dims[1] as f32 * logical_scale).max(f32::EPSILON);
        let zoom = (canvas_size[0] / width).min(canvas_size[1] / height);
        zoom.clamp(MIN_FIT_ZOOM, MAX_ZOOM)
    }
}

/// Pan that keeps the pixels of an image at the same screen position after it
/// grows or shrinks.
///
/// The image stays centred in the viewport, so half of the size change is
/// folded into the offset that the document applied.
pub(super) fn pan_after_growth(
    pan: [f32; 2],
    old: [u32; 2],
    new: [u32; 2],
    offset: [i32; 2],
    points_per_pixel: f32,
) -> [f32; 2] {
    [
        pan[0] + ((new[0] as f32 - old[0] as f32) / 2.0 - offset[0] as f32) * points_per_pixel,
        pan[1] + ((new[1] as f32 - old[1] as f32) / 2.0 - offset[1] as f32) * points_per_pixel,
    ]
}

/// Pan after one plain scroll, keeping a fitting axis still and an overflowing
/// axis inside the image edges.
///
/// The pan offset stays within ±(scaled − canvas)/2 on an axis whose scaled
/// image is larger than the canvas, so no edge moves inside the canvas. A pan
/// already outside that range moves only toward it: a scroll that points
/// outward is ignored, and a scroll toward the range stops at the edge instead
/// of snapping.
pub(crate) fn scroll_pan(
    pan: [f32; 2],
    delta: [f32; 2],
    canvas_size: [f32; 2],
    scaled_image_size: [f32; 2],
) -> [f32; 2] {
    let axis_pan = |axis: usize| {
        let limit = (scaled_image_size[axis] - canvas_size[axis]) / 2.0;
        if limit <= 0.0 {
            return pan[axis];
        }
        let target = pan[axis] + delta[axis];
        if pan[axis] > limit {
            target.min(pan[axis]).max(limit)
        } else if pan[axis] < -limit {
            target.max(pan[axis]).min(-limit)
        } else {
            target.clamp(-limit, limit)
        }
    };
    [axis_pan(0), axis_pan(1)]
}

impl EditorState {
    /// Record the window scale factor used to convert image pixels to points.
    pub fn set_window_scale_factor(&mut self, scale_factor: f32) {
        self.window_scale_factor = scale_factor.max(f32::EPSILON);
    }

    /// Set the zoom.
    ///
    /// Manual zoom stops at [`MIN_ZOOM`], but a zoom that Fit lowered below it
    /// is kept: the floor never raises the current value, so zooming out first
    /// does nothing and zooming in climbs from where Fit left it.
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = zoom.clamp(MIN_ZOOM.min(self.zoom), MAX_ZOOM);
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.set_zoom(self.zoom * factor);
    }

    pub fn reset_zoom(&mut self) {
        self.zoom = 1.0;
    }

    pub fn fit_to_canvas(&mut self, canvas_size: [f32; 2], scale_factor: f32) {
        self.zoom = ViewportTransform::fit_zoom(
            [self.document.width(), self.document.height()],
            canvas_size,
            scale_factor,
        );
        self.pan = [0.0, 0.0];
    }

    /// Choose the open zoom once the first canvas size is known.
    ///
    /// A capture larger than its canvas opens fitted, and a smaller one opens
    /// at 100%. A zero or non-finite canvas keeps the choice pending for the
    /// next frame. Returns whether a zoom was applied.
    pub fn apply_initial_zoom_if_pending(
        &mut self,
        canvas_size: [f32; 2],
        scale_factor: f32,
    ) -> bool {
        if !self.initial_zoom_pending
            || !canvas_size[0].is_finite()
            || !canvas_size[1].is_finite()
            || canvas_size[0] <= 0.0
            || canvas_size[1] <= 0.0
        {
            return false;
        }

        self.initial_zoom_pending = false;
        self.fit_to_canvas(canvas_size, scale_factor);
        self.zoom = self.zoom.min(1.0);
        true
    }

    pub fn pan_by(&mut self, delta: [f32; 2]) {
        self.pan[0] += delta[0];
        self.pan[1] += delta[1];
    }

    pub(super) fn view_points_per_pixel(&self) -> f32 {
        ViewportTransform::logical_scale_at_100_percent(self.window_scale_factor) * self.zoom
    }
}

#[cfg(test)]
#[path = "viewport_tests.rs"]
mod tests;
