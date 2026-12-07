//! The light and dark token tables and the egui visuals built from them.

use egui::{Color32, CornerRadius, Stroke, Theme, ThemePreference, Visuals};
use minisnap_core::config::ThemeSetting;

/// Height of one row of controls.
pub const CONTROL_HEIGHT: f32 = 28.0;
/// Height of a top or bottom bar holding one row of controls.
pub const BAR_HEIGHT: f32 = 46.0;
/// Corner radius of standard controls.
pub const RADIUS_MD: u8 = 7;
/// Corner radius of windows and menus.
pub const RADIUS_LG: u8 = 10;
/// Gap between two controls in a row.
pub const SPACE_SM: f32 = 8.0;
/// Padding inside a form body and gap between its sections.
pub const SPACE_LG: f32 = 20.0;
/// Padding on the sides of a bar and around button labels.
pub const SPACE_MD: f32 = 12.0;
/// Gap between the window's left edge and the close button.
pub const TRAFFIC_LIGHTS_LEADING_MARGIN: f32 = 15.0;
/// Horizontal distance between the origins of two adjacent traffic lights.
pub const TRAFFIC_LIGHTS_RESERVED_STEP: f32 = 23.0;
/// Width reserved for one traffic light button.
pub const TRAFFIC_LIGHTS_RESERVED_BUTTON_WIDTH: f32 = 16.0;
/// x where the top bar content starts, after the window's traffic lights.
pub const TRAFFIC_LIGHTS_INSET: f32 = TRAFFIC_LIGHTS_LEADING_MARGIN
    + 2.0 * TRAFFIC_LIGHTS_RESERVED_STEP
    + TRAFFIC_LIGHTS_RESERVED_BUTTON_WIDTH
    + SPACE_MD;
/// How much `fg` is mixed over the control fill on hover.
pub const HOVER_MIX: f32 = 0.08;
/// How much `fg` is mixed over the control fill while pressed or selected.
pub const PRESSED_MIX: f32 = 0.15;
/// Alpha of the accent fill behind a selection in the inline label field.
pub const INLINE_SELECTION_ALPHA: u8 = 102;
/// Width of the caret in the inline label editor, in logical points.
pub const INLINE_CARET_WIDTH: f32 = 1.5;
/// Width of a keyboard focus ring.
pub const FOCUS_RING_WIDTH: f32 = 2.0;
/// Gap between a control and its keyboard focus ring.
pub const FOCUS_RING_GAP: f32 = 2.0;
/// Width of the border egui draws around windows, widgets, and selections.
const BORDER_WIDTH: f32 = 1.0;

/// One color per design token, plus the theme the set belongs to.
#[derive(Debug, Clone, Copy)]
pub struct Tokens {
    /// Window content.
    pub bg: Color32,
    /// Groups, popovers, and menus.
    pub surface: Color32,
    /// Top and bottom bars.
    pub chrome: Color32,
    /// Behind the image.
    pub canvas: Color32,
    /// Text and icons.
    pub fg: Color32,
    /// Labels and hints.
    pub muted: Color32,
    /// Hairlines.
    pub border: Color32,
    /// Control outlines.
    pub border_strong: Color32,
    /// Button fill.
    pub control: Color32,
    /// Text inputs.
    pub field: Color32,
    /// Selected segment.
    pub seg_active: Color32,
    /// Focus ring.
    pub accent: Color32,
    /// Primary button and switch fill.
    pub accent_solid: Color32,
    /// Primary button fill on hover.
    pub accent_solid_hover: Color32,
    /// Text on the primary button.
    pub on_accent: Color32,
    /// Errors.
    pub danger: Color32,
    /// The dot that marks a running recording.
    pub recording: Color32,
    /// Connected and saved.
    pub success: Color32,
    /// Light square of the checkerboard behind transparent pixels.
    pub checker_light: Color32,
    /// Dark square of the checkerboard behind transparent pixels.
    pub checker_dark: Color32,
    /// The theme this set belongs to.
    pub theme: Theme,
}

impl Tokens {
    /// The light token set.
    pub const fn light() -> Self {
        Self {
            bg: Color32::from_rgb(0xfb, 0xfc, 0xfd),
            surface: Color32::from_rgb(0xff, 0xff, 0xff),
            chrome: Color32::from_rgb(0xf2, 0xf4, 0xf5),
            canvas: Color32::from_rgb(0xe6, 0xe8, 0xea),
            fg: Color32::from_rgb(0x0e, 0x12, 0x17),
            muted: Color32::from_rgb(0x6a, 0x6f, 0x76),
            border: Color32::from_rgb(0xe2, 0xe5, 0xe8),
            border_strong: Color32::from_rgb(0xc7, 0xcb, 0xd0),
            control: Color32::from_rgb(0xff, 0xff, 0xff),
            field: Color32::from_rgb(0xff, 0xff, 0xff),
            seg_active: Color32::from_rgb(0xff, 0xff, 0xff),
            accent: Color32::from_rgb(0x17, 0x79, 0xe1),
            accent_solid: Color32::from_rgb(0x00, 0x65, 0xd2),
            accent_solid_hover: Color32::from_rgb(0x00, 0x52, 0xbe),
            on_accent: Color32::from_rgb(0xff, 0xff, 0xff),
            danger: Color32::from_rgb(0xd0, 0x1d, 0x21),
            recording: Color32::from_rgb(0xe5, 0x30, 0x2e),
            success: Color32::from_rgb(0x00, 0x79, 0x2f),
            checker_light: Color32::from_rgb(0xf7, 0xf8, 0xfa),
            checker_dark: Color32::from_rgb(0xe9, 0xeb, 0xee),
            theme: Theme::Light,
        }
    }

    /// The dark token set.
    pub const fn dark() -> Self {
        Self {
            bg: Color32::from_rgb(0x14, 0x16, 0x19),
            surface: Color32::from_rgb(0x1d, 0x20, 0x23),
            chrome: Color32::from_rgb(0x1a, 0x1d, 0x20),
            canvas: Color32::from_rgb(0x0a, 0x0b, 0x0d),
            fg: Color32::from_rgb(0xec, 0xef, 0xf1),
            muted: Color32::from_rgb(0xa0, 0xa5, 0xab),
            border: Color32::from_rgb(0x2d, 0x31, 0x34),
            border_strong: Color32::from_rgb(0x44, 0x48, 0x4d),
            control: Color32::from_rgb(0x28, 0x2c, 0x2f),
            field: Color32::from_rgb(0x0c, 0x0d, 0x0f),
            seg_active: Color32::from_rgb(0x3e, 0x43, 0x48),
            accent: Color32::from_rgb(0x65, 0xa7, 0xfa),
            accent_solid: Color32::from_rgb(0x00, 0x6b, 0xd9),
            accent_solid_hover: Color32::from_rgb(0x00, 0x58, 0xc4),
            on_accent: Color32::from_rgb(0xff, 0xff, 0xff),
            danger: Color32::from_rgb(0xfd, 0x74, 0x68),
            recording: Color32::from_rgb(0xff, 0x5a, 0x55),
            success: Color32::from_rgb(0x61, 0xcb, 0x7c),
            checker_light: Color32::from_rgb(0x2a, 0x2d, 0x31),
            checker_dark: Color32::from_rgb(0x20, 0x23, 0x27),
            theme: Theme::Dark,
        }
    }
}

static LIGHT_TOKENS: Tokens = Tokens::light();
static DARK_TOKENS: Tokens = Tokens::dark();

/// The token set for the context's active theme.
pub fn tokens(ctx: &egui::Context) -> &'static Tokens {
    match ctx.theme() {
        Theme::Light => &LIGHT_TOKENS,
        Theme::Dark => &DARK_TOKENS,
    }
}

/// Build the egui visuals for one token set.
pub fn visuals(tokens: &Tokens) -> Visuals {
    let mut visuals = match tokens.theme {
        Theme::Light => Visuals::light(),
        Theme::Dark => Visuals::dark(),
    };

    visuals.panel_fill = tokens.bg;
    visuals.window_fill = tokens.surface;
    visuals.window_stroke = Stroke::new(BORDER_WIDTH, tokens.border);
    visuals.extreme_bg_color = tokens.field;
    visuals.faint_bg_color = tokens.chrome;
    visuals.hyperlink_color = tokens.accent;
    visuals.error_fg_color = tokens.danger;
    visuals.selection.bg_fill = mix(tokens.control, tokens.fg, PRESSED_MIX);
    visuals.selection.stroke = Stroke::new(BORDER_WIDTH, tokens.fg);
    visuals.window_corner_radius = CornerRadius::same(RADIUS_LG);
    visuals.menu_corner_radius = CornerRadius::same(RADIUS_LG);
    visuals.clip_rect_margin = FOCUS_RING_GAP + FOCUS_RING_WIDTH;

    for widget in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.corner_radius = CornerRadius::same(RADIUS_MD);
        widget.fg_stroke.color = tokens.fg;
    }

    visuals.widgets.noninteractive.bg_stroke = Stroke::new(BORDER_WIDTH, tokens.border);
    for widget in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widget.bg_stroke = Stroke::new(BORDER_WIDTH, tokens.border_strong);
    }

    visuals.widgets.inactive.bg_fill = tokens.control;
    visuals.widgets.inactive.weak_bg_fill = tokens.control;

    let hover = mix(tokens.control, tokens.fg, HOVER_MIX);
    visuals.widgets.hovered.bg_fill = hover;
    visuals.widgets.hovered.weak_bg_fill = hover;

    let pressed = mix(tokens.control, tokens.fg, PRESSED_MIX);
    visuals.widgets.active.bg_fill = pressed;
    visuals.widgets.active.weak_bg_fill = pressed;
    visuals.widgets.open.bg_fill = pressed;
    visuals.widgets.open.weak_bg_fill = pressed;

    visuals
}

/// Selection fill for the inline label editor.
///
/// It is translucent so the label glyphs stay readable under the selection the
/// canvas paints.
pub fn inline_selection_fill(tokens: &Tokens) -> Color32 {
    Color32::from_rgba_unmultiplied(
        tokens.accent.r(),
        tokens.accent.g(),
        tokens.accent.b(),
        INLINE_SELECTION_ALPHA,
    )
}

/// Stroke of the caret painted at the inline label draft's primary endpoint.
pub fn inline_caret_stroke(tokens: &Tokens) -> Stroke {
    Stroke::new(INLINE_CARET_WIDTH, tokens.accent)
}

/// Apply the Theme setting and both token sets to one context.
pub fn apply(ctx: &egui::Context, setting: ThemeSetting) {
    ctx.set_visuals_of(Theme::Light, visuals(&LIGHT_TOKENS));
    ctx.set_visuals_of(Theme::Dark, visuals(&DARK_TOKENS));
    ctx.set_theme(match setting {
        ThemeSetting::System => ThemePreference::System,
        ThemeSetting::Light => ThemePreference::Light,
        ThemeSetting::Dark => ThemePreference::Dark,
    });
}

/// Blend two opaque colors channel by channel in sRGB.
///
/// `amount` is how much of `overlay` ends up in the result: `0.0` returns
/// `base`, `1.0` returns `overlay`.
pub fn mix(base: Color32, overlay: Color32, amount: f32) -> Color32 {
    let amount = amount.clamp(0.0, 1.0);
    let blend = |base: u8, overlay: u8| -> u8 {
        let base = f32::from(base);
        let overlay = f32::from(overlay);
        (base + (overlay - base) * amount).round() as u8
    };

    Color32::from_rgb(
        blend(base.r(), overlay.r()),
        blend(base.g(), overlay.g()),
        blend(base.b(), overlay.b()),
    )
}

#[cfg(test)]
#[path = "theme_tests.rs"]
mod tests;
