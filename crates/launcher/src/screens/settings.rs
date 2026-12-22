//! The game folder, the source of mods, links and storage.

use super::browse::fact;
use crate::app::{Action, App};
use crate::backend::RegistryAddress;
use crate::dialogs::Dialog;
use crate::icons::Icon;
use crate::link::scheme;
use crate::widgets::{Button, card, field, header, muted, section};
use crate::{focus, theme};
use eframe::egui::Ui;
use patchbay_core::home::Settings;

/// What is typed but not saved yet.
#[derive(Debug, Default)]
pub struct Form {
    address: String,
    key: String,
    /// Whether `patchbay://` links open this program. Asked once, because Windows is asked.
    pub has_links: Option<bool>,
}

impl Form {
    pub fn new(settings: &Settings) -> Self {
        Self {
            address: settings.registry.clone().unwrap_or_default(),
            key: settings.registry_keys.join(", "),
            has_links: None,
        }
    }
}

impl App {
    pub(crate) fn settings_screen(&mut self, ui: &mut Ui) {
        header(ui, "Settings", |_| {});
        card(ui, |ui| self.game_settings(ui));
        card(ui, |ui| self.registry_settings(ui));
        card(ui, |ui| self.link_settings(ui));
        card(ui, |ui| {
            section(ui, "Storage");
            muted(
                ui,
                "Mods that no instance uses any more stay on the disk until you delete them.",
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

    fn registry_settings(&mut self, ui: &mut Ui) {
        section(ui, "Where mods come from");
        let has_own = self.settings.registry.is_some();
        muted(
            ui,
            match RegistryAddress::of(&self.settings) {
                Some(_) if !has_own => {
                    "Patchbay uses its own registry. Enter another one only if you trust the people \
                     who run it: they decide what you are offered."
                }
                _ => {
                    "Enter only a registry whose operators you trust: they decide what you are \
                     offered. The key proves that the data really comes from them."
                }
            },
        );
        ui.label("Address (https) or folder");
        field(ui, &mut self.form.address, |edit| {
            edit.hint_text("https://").desired_width(560.0)
        });
        ui.label("Public key");
        field(ui, &mut self.form.key, |edit| {
            edit.hint_text("64 hexadecimal digits").desired_width(560.0)
        });
        let is_changed = self.form.address.trim()
            != self.settings.registry.as_deref().unwrap_or("")
            || self.form.key.trim() != self.settings.registry_keys.join(", ");
        ui.add_enabled_ui(is_changed, |ui| {
            if ui.add(Button::new("Save")).clicked() {
                let (address, key) = (self.form.address.clone(), self.form.key.clone());
                self.actions.push(Action::SaveRegistry { address, key });
            }
        });
    }

    fn link_settings(&mut self, ui: &mut Ui) {
        section(ui, "Links on websites");
        muted(
            ui,
            "Links that start with patchbay:// can open this program and suggest a mod. It always \
             asks before it installs anything.",
        );
        let has_links = *self.form.has_links.get_or_insert_with(|| {
            std::env::current_exe().is_ok_and(|program| scheme::is_registered(&program))
        });
        if has_links {
            ui.colored_label(theme::GOOD, "Links open Patchbay.");
            if ui.add(Button::new("Stop opening links")).clicked() {
                self.actions.push(Action::RegisterLinks(false));
            }
        } else if ui
            .add(Button::new("Open patchbay:// links with Patchbay"))
            .clicked()
        {
            self.actions.push(Action::RegisterLinks(true));
        }
    }
}
