#[cfg(feature = "gdrive")]
use egui::Sense;
use egui::Vec2;
use minisnap_core::config::UploadDestination;

use crate::editor_state::EditorState;
use crate::icons::Icon;

use super::EditorAction;
use super::canvas::ZOOM_STEP;
use super::toolbar::paint_group_separator;

/// Id of the Upload destination menu popup.
#[cfg(feature = "gdrive")]
pub(super) fn upload_destination_menu_id() -> egui::Id {
    egui::Id::new("upload_destination_menu")
}

/// Width of the zoom percentage button.
const ZOOM_READOUT_WIDTH: f32 = 52.0;

/// Gap between the controls of the zoom group.
const ZOOM_GAP: f32 = 2.0;

/// Width of the four zoom controls.
pub(crate) const ZOOM_GROUP_WIDTH: f32 =
    3.0 * crate::widgets::ICON_BUTTON_WIDTH + ZOOM_READOUT_WIDTH + 3.0 * ZOOM_GAP;

/// Width of the image dimensions readout.
pub(crate) const IMAGE_SIZE_WIDTH: f32 = 124.0;

/// Width of the zoom controls plus the image dimensions readout.
pub(crate) const VIEW_GROUP_WIDTH: f32 =
    ZOOM_GROUP_WIDTH + crate::theme::SPACE_SM + IMAGE_SIZE_WIDTH;

/// Width of the Save button.
const SAVE_BUTTON_WIDTH: f32 = 96.0;

/// Width of the Copy button.
const COPY_BUTTON_WIDTH: f32 = 92.0;

/// Width of the Save and Copy buttons together.
pub(crate) const FILE_GROUP_WIDTH: f32 =
    SAVE_BUTTON_WIDTH + crate::theme::SPACE_SM + COPY_BUTTON_WIDTH;

/// Width of the Upload split button with its destination menu.
#[cfg(feature = "gdrive")]
pub(crate) const UPLOAD_BUTTON_WIDTH: f32 = 195.0;

/// Width of the plain "Upload to SFTP" button without the `gdrive` feature.
#[cfg(not(feature = "gdrive"))]
pub(crate) const UPLOAD_BUTTON_WIDTH: f32 = 168.0;

/// Width of the file actions plus the Upload button.
pub(crate) const ACTIONS_GROUP_WIDTH: f32 =
    FILE_GROUP_WIDTH + crate::theme::SPACE_SM + UPLOAD_BUTTON_WIDTH;

/// Width needed by the whole footer on one row; one input to the editor's
/// minimum window width.
pub(crate) const FOOTER_SINGLE_ROW_WIDTH: f32 = crate::theme::SPACE_MD
    + VIEW_GROUP_WIDTH
    + crate::theme::SPACE_SM
    + ACTIONS_GROUP_WIDTH
    + crate::theme::SPACE_MD;

/// Outer width of the Upload destination menu.
#[cfg(feature = "gdrive")]
const UPLOAD_MENU_WIDTH: f32 = 220.0;

/// Padding on both sides of a menu row, so its focus ring fits inside the menu.
#[cfg(feature = "gdrive")]
const UPLOAD_MENU_ROW_PADDING: f32 = 4.0;

/// Vertical gap between two rows of the Upload destination menu.
#[cfg(feature = "gdrive")]
const UPLOAD_MENU_ROW_SPACING: f32 = 2.0;

pub(super) fn draw_action_bar(
    ctx: &egui::Context,
    state: &mut EditorState,
    destination: UploadDestination,
    fit_requested: &mut bool,
    action: &mut EditorAction,
) {
    crate::widgets::bottom_bar(ctx, "actions", |ui| {
        crate::widgets::bar_group(ui, VIEW_GROUP_WIDTH, crate::theme::SPACE_SM, false, |ui| {
            draw_zoom_group(ui, state, fit_requested);
            paint_group_separator(ui, "footer_separator");
            draw_image_size_group(ui, state);
        });

        crate::widgets::bar_group(
            ui,
            ACTIONS_GROUP_WIDTH,
            crate::theme::SPACE_SM,
            true,
            |ui| {
                draw_file_group(ui, action);
                #[cfg(feature = "gdrive")]
                draw_upload_split(ctx, ui, state, destination, action);
                #[cfg(not(feature = "gdrive"))]
                draw_upload_button(ui, state, destination, action);
            },
        );
    });
}

/// Draw the zoom out, percentage reset, zoom in and Fit controls.
fn draw_zoom_group(ui: &mut egui::Ui, state: &mut EditorState, fit_requested: &mut bool) {
    crate::widgets::bar_group(ui, ZOOM_GROUP_WIDTH, ZOOM_GAP, false, |ui| {
        let zoom_out = crate::widgets::icon_button(ui, Icon::Minus, "Zoom out · ⌘-", false);
        crate::widget_record::record_widget("zoom_out", &zoom_out);
        if zoom_out.clicked() {
            state.zoom_by(1.0 / ZOOM_STEP);
        }

        let reset = crate::widgets::ghost_button(
            ui,
            &format!("{:.0}%", state.zoom * 100.0),
            ZOOM_READOUT_WIDTH,
        )
        .on_hover_text("Actual size · ⌘0");
        crate::widget_record::record_widget("zoom_reset", &reset);
        if reset.clicked() {
            state.reset_zoom();
        }

        let zoom_in = crate::widgets::icon_button(ui, Icon::Plus, "Zoom in · ⌘+", false);
        crate::widget_record::record_widget("zoom_in", &zoom_in);
        if zoom_in.clicked() {
            state.zoom_by(ZOOM_STEP);
        }

        let fit = crate::widgets::icon_button(ui, Icon::Fit, "Fit to window", false);
        crate::widget_record::record_widget("fit", &fit);
        if fit.clicked() {
            *fit_requested = true;
        }
    });
}

/// Draw the image dimensions readout.
fn draw_image_size_group(ui: &mut egui::Ui, state: &EditorState) {
    crate::widgets::bar_group(ui, IMAGE_SIZE_WIDTH, crate::theme::SPACE_SM, false, |ui| {
        let tokens = crate::theme::tokens(ui.ctx());
        let response = ui.add_sized(
            Vec2::new(IMAGE_SIZE_WIDTH, crate::theme::CONTROL_HEIGHT),
            egui::Label::new(
                egui::RichText::new(format!(
                    "{} × {} px",
                    state.document.width(),
                    state.document.height()
                ))
                .color(tokens.muted),
            )
            .selectable(false)
            .wrap_mode(egui::TextWrapMode::Extend),
        );
        crate::widget_record::record_widget("image_size", &response);
    });
}

/// Draw the Save and Copy buttons.
fn draw_file_group(ui: &mut egui::Ui, action: &mut EditorAction) {
    crate::widgets::bar_group(ui, FILE_GROUP_WIDTH, crate::theme::SPACE_SM, false, |ui| {
        let save = crate::widgets::icon_text_button(
            ui,
            crate::widgets::ButtonKind::Default,
            Icon::Save,
            "Save...",
            "⌘S",
            SAVE_BUTTON_WIDTH,
        );
        crate::widget_record::record_widget("save", &save);
        if save.clicked() {
            *action = EditorAction::Save;
        }

        let copy = crate::widgets::icon_text_button(
            ui,
            crate::widgets::ButtonKind::Default,
            Icon::Copy,
            "Copy",
            "⌘C",
            COPY_BUTTON_WIDTH,
        );
        crate::widget_record::record_widget("copy", &copy);
        if copy.clicked() {
            *action = EditorAction::Copy;
        }
    });
}

/// Draw the plain "Upload to SFTP" button used without the `gdrive` feature.
#[cfg(not(feature = "gdrive"))]
fn draw_upload_button(
    ui: &mut egui::Ui,
    state: &EditorState,
    destination: UploadDestination,
    action: &mut EditorAction,
) {
    let upload = ui
        .add_enabled_ui(!state.is_uploading(), |ui| {
            crate::widgets::icon_text_button(
                ui,
                crate::widgets::ButtonKind::Primary,
                Icon::Upload,
                "Upload to SFTP",
                "",
                UPLOAD_BUTTON_WIDTH,
            )
        })
        .inner;
    crate::widget_record::record_widget("upload", &upload);
    if upload.clicked() {
        *action = EditorAction::Upload(destination);
    }
}

/// Label of the Upload button for a destination.
#[cfg(feature = "gdrive")]
fn upload_label(destination: UploadDestination) -> &'static str {
    match destination {
        UploadDestination::Sftp => "Upload to SFTP",
        UploadDestination::GDrive => "Upload to Google Drive",
    }
}

/// Close the destination menu when it is the open popup.
#[cfg(feature = "gdrive")]
fn close_upload_menu_if_open(ctx: &egui::Context) {
    let id = upload_destination_menu_id();
    if ctx.memory(|memory| memory.is_popup_open(id)) {
        ctx.memory_mut(|memory| memory.close_popup());
    }
}

#[cfg(feature = "gdrive")]
fn draw_upload_split(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut EditorState,
    destination: UploadDestination,
    action: &mut EditorAction,
) {
    let busy = state.is_uploading();
    let (upload, chevron) = crate::widgets::split_button(
        ui,
        upload_label(destination),
        UPLOAD_BUTTON_WIDTH,
        !busy,
        Icon::Upload,
        "upload",
    );
    crate::widget_record::record_widget("upload", &upload);
    crate::widget_record::record_widget("upload_menu", &chevron);

    if upload.clicked() {
        *action = EditorAction::Upload(destination);
        close_upload_menu_if_open(ctx);
    }

    if chevron.clicked() {
        ctx.memory_mut(|memory| memory.toggle_popup(upload_destination_menu_id()));
    }

    if ctx.memory(|memory| memory.is_popup_open(upload_destination_menu_id())) {
        draw_upload_menu(ctx, state, destination, &chevron, action);
    } else {
        chevron.on_hover_text("Upload destination");
    }
}

#[cfg(feature = "gdrive")]
fn draw_upload_menu(
    ctx: &egui::Context,
    state: &mut EditorState,
    destination: UploadDestination,
    chevron: &egui::Response,
    action: &mut EditorAction,
) {
    let id = upload_destination_menu_id();
    let style = ctx.style();
    let frame = egui::Frame::popup(&style);
    let content_width = (UPLOAD_MENU_WIDTH - frame.total_margin().sum().x).max(0.0);
    let busy = state.is_uploading();

    let mut selection = None;
    let mut toggle_public = false;

    let area = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .fixed_pos(chevron.rect.right_top())
        .sense(Sense::CLICK | Sense::DRAG)
        .show(ctx, |ui| {
            let shown = frame.show(ui, |ui| {
                ui.set_max_width(content_width);
                egui::Frame::NONE
                    .inner_margin(UPLOAD_MENU_ROW_PADDING)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = UPLOAD_MENU_ROW_SPACING;
                        ui.add_enabled_ui(!busy, |ui| {
                            let sftp = crate::widgets::checked_menu_row(
                                ui,
                                "SFTP",
                                destination == UploadDestination::Sftp,
                            );
                            crate::widget_record::record_widget("destination_sftp", &sftp);
                            if sftp.clicked() {
                                selection = Some(UploadDestination::Sftp);
                            }

                            let gdrive = crate::widgets::checked_menu_row(
                                ui,
                                "Google Drive",
                                destination == UploadDestination::GDrive,
                            );
                            crate::widget_record::record_widget("destination_gdrive", &gdrive);
                            if gdrive.clicked() {
                                selection = Some(UploadDestination::GDrive);
                            }

                            ui.separator();

                            let public = crate::widgets::checked_menu_row(
                                ui,
                                "Public link",
                                state.gdrive_public_link,
                            );
                            crate::widget_record::record_widget("gdrive_public_link", &public);
                            if public.clicked() {
                                toggle_public = true;
                            }
                        });
                    });
            });
            crate::widget_record::record_widget("upload_menu_panel", &shown.response);
            drop(shown);
        });

    if let Some(destination) = selection {
        *action = EditorAction::SelectUploadDestination(destination);
        close_upload_menu_if_open(ctx);
        return;
    }

    if toggle_public {
        state.gdrive_public_link = !state.gdrive_public_link;
    }

    let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
    let pressed_outside = ctx
        .input(|input| {
            input.events.iter().find_map(|event| match event {
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    ..
                } => Some(*pos),
                _ => None,
            })
        })
        .is_some_and(|pos| !area.response.rect.contains(pos) && !chevron.rect.contains(pos));
    let clicked_outside = area.response.clicked_elsewhere() && chevron.clicked_elsewhere();
    if escape || clicked_outside || pressed_outside {
        close_upload_menu_if_open(ctx);
    }
}

#[cfg(test)]
#[path = "footer_tests.rs"]
mod tests;
