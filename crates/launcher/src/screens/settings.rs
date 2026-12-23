//! The game folder and storage.

use super::browse::fact;
use crate::app::{Action, App};
use crate::dialogs::Dialog;
use crate::focus;
use crate::icons::Icon;
use crate::widgets::{Button, card, header, muted, section};
use eframe::egui::Ui;

impl App {
    pub(crate) fn settings_screen(&mut self, ui: &mut Ui) {
        header(ui, "Settings", |_| {});
        card(ui, |ui| self.game_settings(ui));
        card(ui, |ui| {
            section(ui, "Storage");
            muted(
                ui,
                "Every mod is on the disk once, however many instances use it, and old versions are \
                 deleted by themselves. Mods that no instance uses any more stay until you delete \
                 them, so that you can add them again without a download.",
            );
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(Button::new("Delete unused mods").icon(Icon::Trash))
                    .clicked()
                {
                    self.actions.push(Action::CleanCache);
                }
                if ui
                    .add(Button::new("Open the Patchbay folder").icon(Icon::Folder))
                    .clicked()
                {
                    let folder = self.backend.home.folder().to_owned();
                    self.actions.push(Action::OpenFolder(folder));
                }
            });
        });
        muted(
            ui,
            "Ctrl and + or \u{2212} change the size of everything, Ctrl and 0 resets it.",
        );
    }

    fn game_settings(&mut self, ui: &mut Ui) {
        section(ui, "The game");
        let is_chosen = self.chosen_game_folder().is_some();
        let game = self
            .examined
            .as_ref()
            .and_then(|examined| examined.game.clone());
        match &game {
            None => {
                muted(
                    ui,
                    "STAGE TOUR was not found. Install it in Steam, or choose its folder.",
                );
            }
            Some(game) => {
                let how = if is_chosen {
                    "Folder, chosen by you"
                } else {
                    "Folder, found in Steam"
                };
                fact(ui, how, &game.game.folder.display().to_string());
                let version = self
                    .shop
                    .as_ref()
                    .and_then(|shop| shop.games.builds.get(&game.build));
                let version = version.map(|known| format!("{}, ", known.version));
                let text = format!(
                    "{}Steam build {} ({})",
                    version.unwrap_or_default(),
                    game.game.steam_build,
                    game.build
                );
                fact(ui, "Version", &text);
                let text = match (game.has_patchbay, game.has_files) {
                    (true, _) => {
                        "version.dll and patchbay.ini are in the game folder. They do nothing when \
                         you start the game normally from Steam."
                    }
                    (_, true) => {
                        "Only patchbay.ini is left in the game folder. version.dll was removed or \
                         belongs to another program."
                    }
                    _ => "Patchbay is not in the game folder.",
                };
                fact(ui, "Patchbay in the game", text);
            }
        }
        ui.horizontal_wrapped(|ui| {
            let choose = ui.add(Button::new("Choose another folder").icon(Icon::Folder));
            focus::start(&choose);
            if choose.clicked() {
                self.actions.push(Action::PickGameFolder);
            }
            if is_chosen && ui.add(Button::new("Find it in Steam")).clicked() {
                self.actions.push(Action::ForgetGameFolder);
            }
            let Some(game) = &game else { return };
            if game.has_files {
                let button = Button::new("Remove Patchbay from the game").icon(Icon::Trash);
                if ui.add(button.danger()).clicked() {
                    self.actions.push(Action::Ask(Dialog::RemovePatchbay));
                }
            }
            if !game.has_patchbay
                && ui
                    .add(Button::new("Add Patchbay to the game").primary())
                    .clicked()
            {
                self.actions.push(Action::InstallPatchbay);
            }
        });
    }
}
