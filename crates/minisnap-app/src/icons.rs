//! The icon masks embedded in the binary and the textures painted from them.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, Context, Rect, TextureHandle, TextureOptions};

/// One icon of the app's icon set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Select,
    Arrow,
    Rectangle,
    Ellipse,
    Highlight,
    Text,
    Callout,
    Blur,
    Crop,
    Resize,
    Undo,
    Redo,
    Plus,
    Minus,
    Fit,
    Copy,
    Save,
    Upload,
    Chevron,
    Check,
    X,
    Reset,
    Lock,
    Unlock,
    Warn,
    Play,
    Pause,
    Layers,
    Eye,
    EyeOff,
    ArrowUp,
    ArrowDown,
}

impl Icon {
    /// Every icon the app embeds, in a fixed order.
    pub const ALL: [Icon; 32] = [
        Icon::Select,
        Icon::Arrow,
        Icon::Rectangle,
        Icon::Ellipse,
        Icon::Highlight,
        Icon::Text,
        Icon::Callout,
        Icon::Blur,
        Icon::Crop,
        Icon::Resize,
        Icon::Undo,
        Icon::Redo,
        Icon::Plus,
        Icon::Minus,
        Icon::Fit,
        Icon::Copy,
        Icon::Save,
        Icon::Upload,
        Icon::Chevron,
        Icon::Check,
        Icon::X,
        Icon::Reset,
        Icon::Lock,
        Icon::Unlock,
        Icon::Warn,
        Icon::Play,
        Icon::Pause,
        Icon::Layers,
        Icon::Eye,
        Icon::EyeOff,
        Icon::ArrowUp,
        Icon::ArrowDown,
    ];

    /// The 40×40 alpha mask rendered from the icon's SVG.
    fn png(self) -> &'static [u8] {
        match self {
            Icon::Select => include_bytes!("../../../assets/icons/select.png"),
            Icon::Arrow => include_bytes!("../../../assets/icons/arrow.png"),
            Icon::Rectangle => include_bytes!("../../../assets/icons/rectangle.png"),
            Icon::Ellipse => include_bytes!("../../../assets/icons/ellipse.png"),
            Icon::Highlight => include_bytes!("../../../assets/icons/highlight.png"),
            Icon::Text => include_bytes!("../../../assets/icons/text.png"),
            Icon::Callout => include_bytes!("../../../assets/icons/callout.png"),
            Icon::Blur => include_bytes!("../../../assets/icons/blur.png"),
            Icon::Crop => include_bytes!("../../../assets/icons/crop.png"),
            Icon::Resize => include_bytes!("../../../assets/icons/resize.png"),
            Icon::Undo => include_bytes!("../../../assets/icons/undo.png"),
            Icon::Redo => include_bytes!("../../../assets/icons/redo.png"),
            Icon::Plus => include_bytes!("../../../assets/icons/plus.png"),
            Icon::Minus => include_bytes!("../../../assets/icons/minus.png"),
            Icon::Fit => include_bytes!("../../../assets/icons/fit.png"),
            Icon::Copy => include_bytes!("../../../assets/icons/copy.png"),
            Icon::Save => include_bytes!("../../../assets/icons/save.png"),
            Icon::Upload => include_bytes!("../../../assets/icons/upload.png"),
            Icon::Chevron => include_bytes!("../../../assets/icons/chevron.png"),
            Icon::Check => include_bytes!("../../../assets/icons/check.png"),
            Icon::X => include_bytes!("../../../assets/icons/x.png"),
            Icon::Reset => include_bytes!("../../../assets/icons/reset.png"),
            Icon::Lock => include_bytes!("../../../assets/icons/lock.png"),
            Icon::Unlock => include_bytes!("../../../assets/icons/unlock.png"),
            Icon::Warn => include_bytes!("../../../assets/icons/warn.png"),
            Icon::Play => include_bytes!("../../../assets/icons/play.png"),
            Icon::Pause => include_bytes!("../../../assets/icons/pause.png"),
            Icon::Layers => include_bytes!("../../../assets/icons/layers.png"),
            Icon::Eye => include_bytes!("../../../assets/icons/eye.png"),
            Icon::EyeOff => include_bytes!("../../../assets/icons/eye-off.png"),
            Icon::ArrowUp => include_bytes!("../../../assets/icons/arrow-up.png"),
            Icon::ArrowDown => include_bytes!("../../../assets/icons/arrow-down.png"),
        }
    }
}

/// Decode the embedded menu bar template image.
///
/// The PNG is the 36×36 alpha mask rendered from `assets/menubar.svg`; macOS
/// scales it to 18 pt and tints it for the current menu bar appearance.
pub(crate) fn tray_icon_rgba() -> Result<image::RgbaImage, String> {
    decode_tray_image(include_bytes!("../../../assets/menubar@2x.png"))
}

/// Decode the embedded stop template image shown while a recording runs.
///
/// The PNG is the 36×36 alpha mask rendered from `assets/menubar-stop.svg`.
pub(crate) fn tray_stop_icon_rgba() -> Result<image::RgbaImage, String> {
    decode_tray_image(include_bytes!("../../../assets/menubar-stop@2x.png"))
}

/// Decode one embedded menu bar template image.
fn decode_tray_image(bytes: &[u8]) -> Result<image::RgbaImage, String> {
    image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map(image::DynamicImage::into_rgba8)
        .map_err(|err| format!("the tray image could not be decoded: {err}"))
}

/// The textures one context has loaded, one per icon.
type IconTextures = HashMap<Icon, TextureHandle>;

fn textures_id() -> egui::Id {
    egui::Id::new("minisnap_icons")
}

/// Decode every icon mask and load it as a texture on this context.
pub fn install(ctx: &Context) -> Result<(), String> {
    let mut textures = HashMap::with_capacity(Icon::ALL.len());
    for icon in Icon::ALL {
        let image = image::load_from_memory(icon.png())
            .map_err(|err| format!("the {icon:?} icon mask could not be decoded: {err}"))?;
        let rgba = image.to_rgba8();
        let size = [rgba.width() as usize, rgba.height() as usize];
        let mask = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
        let handle = ctx.load_texture(
            format!("minisnap_icon_{icon:?}"),
            mask,
            TextureOptions::LINEAR,
        );
        textures.insert(icon, handle);
    }

    ctx.data_mut(|data| data.insert_temp(textures_id(), Arc::new(textures)));
    Ok(())
}

/// The texture an installed icon is painted from, for tests that identify a
/// painted icon.
#[cfg(test)]
pub(crate) fn installed_texture_id(ctx: &Context, icon: Icon) -> Option<egui::TextureId> {
    ctx.data(|data| data.get_temp::<Arc<IconTextures>>(textures_id()))
        .and_then(|textures| textures.get(&icon).map(|handle| handle.id()))
}

/// Paint one icon into `rect`, multiplied by `tint`.
pub fn paint(ui: &egui::Ui, icon: Icon, rect: Rect, tint: Color32) {
    let handle = ui
        .ctx()
        .data(|data| data.get_temp::<Arc<IconTextures>>(textures_id()))
        .and_then(|textures| textures.get(&icon).cloned());
    let Some(handle) = handle else {
        tracing::error!("icons::install must run on this context before icons::paint");
        return;
    };

    let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    ui.painter().image(handle.id(), rect, uv, tint);
}

#[cfg(test)]
#[path = "icons_tests.rs"]
mod tests;
