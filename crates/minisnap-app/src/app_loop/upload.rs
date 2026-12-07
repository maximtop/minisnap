use minisnap_core::config::UploadDestination;
#[cfg(feature = "gdrive")]
use minisnap_core::config::{GDriveConfig, SecretKey};
use minisnap_core::filename::FileExtension;
#[cfg(feature = "gdrive")]
use minisnap_core::upload::GoogleDriveUploader;
use winit::window::WindowId;

use crate::editor_state::UploadId;
use crate::runtime::{self, UploadBackendConfig, UploadServices};

use super::AppState;
#[cfg(feature = "gdrive")]
use super::prefs::config_load_error_at;

impl AppState {
    pub(super) fn start_upload(&mut self, window_id: WindowId, destination: UploadDestination) {
        if self.window_host.is_uploading(window_id) {
            return;
        }
        let Some(document) = self.window_host.document_for(window_id) else {
            return;
        };
        #[cfg(feature = "gdrive")]
        let make_public = self
            .window_host
            .gdrive_public_link_for(window_id)
            .unwrap_or(self.config.gdrive.public_by_default);
        #[cfg(feature = "gdrive")]
        let backend = match destination {
            UploadDestination::Sftp => UploadBackendConfig::Sftp(self.config.sftp.clone()),
            UploadDestination::GDrive => UploadBackendConfig::GoogleDrive {
                config: self.config.gdrive.clone(),
                make_public,
            },
        };
        // The feature-off session is on SFTP and its UI only offers SFTP. Should
        // a Drive request still arrive, upload to SFTP rather than dropping it,
        // so no Drive target can reach a retry.
        #[cfg(not(feature = "gdrive"))]
        let backend = {
            if destination == UploadDestination::GDrive {
                tracing::warn!(
                    "a Google Drive upload was requested without the gdrive feature; uploading to SFTP instead"
                );
            }
            UploadBackendConfig::Sftp(self.config.sftp.clone())
        };
        let snapshot = runtime::snapshot_for_export(document);
        let filename = minisnap_core::filename::next_screenshot_filename(
            &self.config.filename_template,
            FileExtension::Png,
        );
        let upload_id = UploadId::next(&mut self.last_upload_id);

        self.busy.start_upload();
        self.window_host.begin_upload(window_id, upload_id);
        runtime::spawn_upload(
            &self.async_rt,
            window_id,
            upload_id,
            snapshot,
            filename,
            backend,
            UploadServices {
                secrets: self.secrets.clone(),
                clipboard: self.clipboard.clone(),
                notifier: self.notifier.clone(),
                proxy: self.proxy.clone(),
            },
        );
    }

    #[cfg(feature = "gdrive")]
    pub(super) fn connect_gdrive(&mut self) {
        let prepared = self.window_host.prefs_state_mut().map(|state| {
            match state.build_gdrive_auth_request() {
                Ok((config, client_secret)) => {
                    state.gdrive_auth_in_progress = true;
                    state.status_banner = None;
                    Ok((config, client_secret))
                }
                Err(err) => Err(err),
            }
        });

        match prepared {
            Some(Ok((config, client_secret))) => {
                self.window_host.request_prefs_redraw();
                self.busy.start_gdrive_auth();
                runtime::spawn_gdrive_auth(
                    &self.async_rt,
                    config,
                    client_secret,
                    self.secrets.clone(),
                    self.proxy.clone(),
                );
            }
            Some(Err(err)) => self.set_prefs_status(err, true),
            None => {}
        }
    }

    #[cfg(feature = "gdrive")]
    pub(super) fn disconnect_gdrive(&mut self) {
        let result = GoogleDriveUploader::new(self.config.gdrive.clone(), self.secrets.clone())
            .disconnect()
            .map_err(|err| err.to_string());
        self.window_host.update_gdrive_disconnect_result(result);
    }

    #[cfg(feature = "gdrive")]
    pub(super) fn finish_gdrive_auth(
        &mut self,
        result: Result<(GDriveConfig, Option<String>), String>,
    ) {
        self.busy.finish_gdrive_auth();
        let (config, client_secret) = match result {
            Ok(value) => value,
            Err(err) => {
                self.window_host.update_gdrive_auth_error(err);
                self.maybe_install_update();
                return;
            }
        };

        let mut warnings = Vec::new();
        let mut saved_secret = None;
        if let Some(secret) = client_secret.as_deref() {
            match self.secrets.set(SecretKey::GDriveClientSecret, secret) {
                Ok(()) => saved_secret = Some(secret.to_string()),
                Err(err) => warnings.push(format!("the client secret could not be saved: {err}")),
            }
        }

        self.refresh_config_load_error();
        if self.config_load_error.is_none() {
            self.config_load_error = config_load_error_at(&self.config_path);
        }
        self.config.gdrive = config.clone();
        self.config.editor_window = self.window_host.editor_window_frame();
        let mut saved_config = false;
        match &self.config_load_error {
            Some(error) => warnings.push(format!(
                "config.toml could not be written because it is malformed: {error}"
            )),
            None => match self.config.save(&self.config_path) {
                Ok(()) => {
                    self.last_saved_tool_defaults = self.config.tool_defaults;
                    saved_config = true;
                }
                Err(err) => warnings.push(format!("config.toml could not be written: {err}")),
            },
        }

        let warning = (!warnings.is_empty()).then(|| warnings.join(". "));
        self.window_host.update_gdrive_connected(&config, warning);

        let saved_config = saved_config.then_some(&config);
        if let Some(state) = self.window_host.prefs_state_mut() {
            state.note_saved_drive(saved_config, saved_secret.as_deref());
        }
        self.maybe_install_update();
    }
}
