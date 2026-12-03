use super::App;
use crate::ui::session::{SavedTab, Session};
use eframe::{Storage, egui};
use std::{ffi::OsStr, path::PathBuf};

impl App {
    pub(super) fn restore_session(&mut self, ctx: &egui::Context, storage: &dyn Storage) {
        let Some(session) = Session::read(storage) else {
            return;
        };
        self.colour_syntax = session.colour_syntax;
        for saved in session.tabs {
            let mut tab = self.empty_tab();
            if let Some(directory) = saved.directory.map(PathBuf::from) {
                tab.view
                    .open_restoring(ctx, directory.clone(), Some(saved.selection));
                tab.directory = Some(directory);
            }
            self.tabs.push(tab);
        }
        self.activate(
            ctx,
            session.active.min(self.tabs.len().saturating_sub(1)),
            false,
        );
    }

    pub(super) fn save_session(&self, storage: &mut dyn Storage) {
        Session {
            tabs: self
                .tabs
                .iter()
                .map(|tab| SavedTab {
                    directory: tab.path().map(|path| path.as_os_str()).map(OsStr::to_owned),
                    selection: tab.view.saved_selection(),
                })
                .collect(),
            active: self.active,
            colour_syntax: self.colour_syntax,
        }
        .write(storage);
    }
}
