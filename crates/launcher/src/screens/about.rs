//! What Patchbay is, and what it is not.

use crate::app::{Action, App};
use crate::backend::VERSION;
use crate::widgets::{card, link, muted, section};
use crate::{logo, theme};
use eframe::egui::{RichText, Sense, Ui, Vec2};

impl App {
    pub(crate) fn about_screen(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(84.0), Sense::hover());
            logo::paint(ui.painter(), rect);
            ui.vertical(|ui| {
                ui.add_space(14.0);
                ui.label(RichText::new("Patchbay").font(theme::title(32.0)));
                muted(
                    ui,
                    format!("Mods for STAGE TOUR \u{00b7} version {VERSION}"),
                );
            });
        });
        ui.add_space(12.0);
        self.update_line(ui);
        for (title, text) in [
            (
                "An unofficial project by fans",
                "Patchbay is made by the community. It does not belong to RedOctane or \
                 anybody else who makes STAGE TOUR, and they have neither approved nor tested it. If the game \
                 has a problem, try it without mods before you report it to them. STAGE TOUR is a \
                 trademark of its owner.",
            ),
            (
                "What it changes",
                "Two files next to the game, version.dll and patchbay.ini. No file of the game is \
                 touched, and a normal start from Steam is the unchanged game. You can remove both \
                 files in the settings.",
            ),
            (
                "Fair play",
                "While mods are on, Patchbay blocks the game's score upload and achievements, and \
                 switches off the search for strangers. It does not unlock paid content and does \
                 not extract songs.",
            ),
            (
                "Safety, honestly",
                "Mods run in a sandbox. They can change the game, but they cannot open your files, \
                 start programs or reach anything else on your PC. They can only use the internet \
                 for the sites you see before you install them. Patchbay makes sure of this by \
                 reading the code of every mod before the game starts. No check is perfect, so \
                 install mods from people you trust.",
            ),
        ] {
            card(ui, |ui| {
                section(ui, title);
                muted(ui, text);
            });
        }
        // It comes with Patchbay's own files, so it is there after the first look at the game.
        let licences = self.backend.components.licences();
        if licences.is_file() && link(ui, "Licences of the parts").clicked() {
            // Windows opens a text in the editor.
            self.actions.push(Action::OpenFolder(licences));
        }
    }
}
