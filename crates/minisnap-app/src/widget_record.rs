//! Widget recording for the headless UI tests.
//!
//! The UI modules call these helpers in every build, with no `#[cfg(test)]`
//! at the call site; the helpers record only in test builds and do nothing
//! otherwise.

/// Remember where a widget was drawn so a test can click it.
#[inline]
pub(crate) fn record_widget(key: &'static str, response: &egui::Response) {
    #[cfg(test)]
    crate::test_support::record_widget(key, response);
    #[cfg(not(test))]
    let _ = (key, response);
}

/// Remember the rectangle of a widget or area so a test can measure it.
#[inline]
pub(crate) fn record_widget_rect(key: &'static str, rect: egui::Rect) {
    #[cfg(test)]
    crate::test_support::record_widget_rect(key, rect);
    #[cfg(not(test))]
    let _ = (key, rect);
}
