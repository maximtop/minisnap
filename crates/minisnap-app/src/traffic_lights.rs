//! Geometry of the native window buttons on the first toolbar row.

/// Placement of the three native window buttons in their container view.
///
/// All lengths and positions are AppKit points. `origins` holds the bottom
/// left corner of each button, in close, minimize, zoom order. The y values
/// are measured upward from the bottom of the unflipped container.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TrafficLightLayout {
    /// Height of the container that holds the three buttons.
    pub container_height: f64,
    /// Bottom left corner of the close, minimize, and zoom buttons.
    pub origins: [[f64; 2]; 3],
}

/// Place three evenly spaced buttons on the centre line of a bar.
///
/// `button_height` is the height of one button, `step` is the distance
/// between two adjacent origins, and `leading_margin` is the distance from
/// the container's left edge to the close button.
pub(crate) fn layout(
    bar_height: f64,
    button_height: f64,
    step: f64,
    leading_margin: f64,
) -> TrafficLightLayout {
    let y = (bar_height - button_height) / 2.0;
    let origins = std::array::from_fn(|index| [leading_margin + index as f64 * step, y]);

    TrafficLightLayout {
        container_height: bar_height,
        origins,
    }
}

#[cfg(test)]
#[path = "traffic_lights_tests.rs"]
mod tests;
