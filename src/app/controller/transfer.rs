use std::path::Path;

use tracing::{info, warn};

use super::App;
use super::edits::PickPurpose;
use crate::app::geometry::MonitorMatch;
use crate::app::visibility::VisibilityEvent;
use crate::model::config::Config;
use crate::platform::windows::shell::PickKind;
use crate::services::config_store;

const EXPORT_FILE: PickKind<'static> = PickKind::Save {
    file_name: "config.json",
    filters: &[("JSON files", "*.json")],
};
const IMPORT_FILE: PickKind<'static> = PickKind::File {
    filters: &[("JSON files", "*.json"), ("All files", "*.*")],
};

struct ImportSummary<'a> {
    path: &'a str,
    backup: &'a str,
    adjusted: usize,
    monitor_missing: bool,
    saved: bool,
}

impl ImportSummary<'_> {
    fn message(&self) -> String {
        let name = Path::new(self.path).file_name().map_or_else(
            || self.path.to_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        let mut message = format!(
            "Imported {name}. The previous configuration is kept as {}.",
            self.backup
        );
        match self.adjusted {
            0 => {}
            1 => message.push_str(" 1 value in the file was adjusted (see the log)."),
            count => message.push_str(&format!(
                " {count} values in the file were adjusted (see the log)."
            )),
        }
        if self.monitor_missing {
            message.push_str(
                " The monitor in the file is not connected, so the dock is on the primary monitor.",
            );
        }
        if !self.saved {
            message.push_str(
                " It could not be written to the config file and is lost when RustDock quits.",
            );
        }
        message
    }
}

impl App {
    pub(super) fn export_config(&mut self) {
        self.settle_edits();
        self.start_pick(
            PickPurpose::ExportConfig,
            "Export configuration",
            EXPORT_FILE,
        );
    }

    pub(super) fn import_config(&mut self) {
        if !self.persistence.enabled {
            self.show_transfer(
                "Nothing can be imported: saving is disabled for this session.",
                true,
            );
            return;
        }
        self.settle_edits();
        self.start_pick(
            PickPurpose::ImportConfig,
            "Import configuration",
            IMPORT_FILE,
        );
    }

    pub(super) fn finish_export(&mut self, path: &str) {
        match config_store::save(Path::new(path), &self.stored_config()) {
            Ok(()) => {
                info!(%path, "config exported");
                self.show_transfer(&format!("Exported the configuration to {path}."), false);
            }
            Err(error) => {
                warn!(%path, %error, "config could not be exported");
                self.show_transfer(
                    &format!("The configuration could not be exported to {path}: {error}"),
                    true,
                );
            }
        }
    }

    pub(super) fn finish_import(&mut self, path: &str) {
        let imported = match config_store::import(Path::new(path)) {
            Ok(imported) => imported,
            Err(error) => {
                info!(%path, %error, "config import rejected");
                self.show_transfer(&format!("Nothing was imported. {error}"), true);
                return;
            }
        };
        let backup = match config_store::backup_before_import(
            &self.persistence.path,
            &self.stored_config(),
        ) {
            Ok(backup) => backup,
            Err(error) => {
                warn!(%path, %error, "config import stopped: no backup of the current config");
                self.show_transfer(
                    &format!(
                        "Nothing was imported: the current configuration could not be kept as a backup ({error})."
                    ),
                    true,
                );
                return;
            }
        };
        for issue in &imported.adjusted {
            info!(?issue, "imported value adjusted");
        }
        let adjusted = imported.adjusted.len();
        let saved = self.replace_config(imported.config);
        let monitor_missing = self.config.dock.monitor.is_some()
            && self
                .placement
                .as_ref()
                .is_some_and(|placement| placement.matched == MonitorMatch::Primary);
        info!(%path, backup = %backup.display(), adjusted, monitor_missing, saved, "config imported");
        let backup = backup
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let summary = ImportSummary {
            path,
            backup: &backup,
            adjusted,
            monitor_missing,
            saved,
        };
        self.show_transfer(&summary.message(), false);
    }

    fn replace_config(&mut self, mut config: Config) -> bool {
        let behavior = config.dock.behavior;
        config.dock.behavior = self.config.dock.behavior;
        self.persistence.stored_monitor = config.dock.monitor.clone();
        self.config = config;
        self.unfilled.clear();
        self.commit_pending = false;
        self.commit_timer.stop();
        self.sync_recycle_bin_watch();
        self.relayout();
        if behavior != self.config.dock.behavior {
            self.drive(VisibilityEvent::BehaviorChanged(behavior));
        }
        let saved = self.save();
        let views = self.item_views();
        if let Some(settings) = &mut self.settings {
            settings.fill_dock(&self.config);
            settings.fill_items(&self.config, views, None);
        }
        self.refresh_preview();
        saved
    }

    fn settle_edits(&mut self) {
        self.flush_typed_numbers();
        self.commit_edits();
    }

    fn show_transfer(&self, message: &str, failed: bool) {
        if let Some(settings) = &self.settings {
            settings.show_config_status(message, failed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary<'a>(adjusted: usize, monitor_missing: bool, saved: bool) -> ImportSummary<'a> {
        ImportSummary {
            path: "D:\\Backups\\dock.json",
            backup: "config.before-import.json",
            adjusted,
            monitor_missing,
            saved,
        }
    }

    #[test]
    fn a_clean_import_names_the_file_and_the_backup() {
        assert_eq!(
            summary(0, false, true).message(),
            "Imported dock.json. The previous configuration is kept as config.before-import.json."
        );
    }

    #[test]
    fn adjustments_a_missing_monitor_and_a_failed_save_are_each_reported() {
        let message = summary(1, false, true).message();
        assert!(message.contains(" 1 value in the file was adjusted"));
        let message = summary(3, false, true).message();
        assert!(message.contains(" 3 values in the file were adjusted"));
        let message = summary(0, true, true).message();
        assert!(message.contains("monitor in the file is not connected"));
        let message = summary(0, false, false).message();
        assert!(message.contains("lost when RustDock quits"));
    }
}
