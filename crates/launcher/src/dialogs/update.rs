//! The question about a newer Patchbay, and what is said if the update did not work.

use super::{Next, buttons, title};
use crate::app::Action;
use crate::backend::VERSION;
use crate::focus;
use crate::updates::Offer;
use crate::widgets::{Button, card, muted, problem_card, size};
use eframe::egui::{ScrollArea, Ui};
use patchbay_core::diagnostic::Diagnostic;

/// `by_itself` if nobody has clicked on anything to see it.
pub(super) fn offer_dialog(
    ui: &mut Ui,
    offer: &Offer,
    by_itself: bool,
    is_playing: bool,
    height: f32,
) -> Next {
    let release = &offer.release;
    title(ui, &format!("Patchbay {} is available", release.version));
    muted(
        ui,
        format!(
            "You have version {VERSION}. The download is {}, and then Patchbay restarts by itself. \
             Your mods, settings and saves stay.",
            size(release.size)
        ),
    );
    if !release.notes.trim().is_empty() {
        let list = ScrollArea::vertical().max_height((height - 90.0).max(120.0));
        focus::scroll(ui, list, |ui| card(ui, |ui| offer.notes.show(ui)));
    }
    if is_playing {
        muted(ui, "Close the game before you update.");
    } else if by_itself {
        muted(
            ui,
            "\u{201c}Later\u{201d} asks again the next time you open Patchbay. Until then you find \
             this on the page About.",
        );
    }
    buttons(ui, "Later", |ui| {
        let button = ui.add_enabled(!is_playing, Button::new("Update now").primary());
        // What appears by itself is not accepted by a press that was meant for something else.
        if !by_itself && !is_playing {
            focus::start(&button);
        }
        button
            .clicked()
            .then(|| Action::UpdatePatchbay(release.clone()))
    })
}

pub(super) fn failed_dialog(ui: &mut Ui, problem: &Diagnostic, page: &str, height: f32) -> Next {
    title(ui, "Patchbay was not updated");
    let list = ScrollArea::vertical().max_height(height);
    focus::scroll(ui, list, |ui| problem_card(ui, problem, |_| {}));
    buttons(ui, "Close", |ui| {
        ui.add(Button::new("Open the download page").primary())
            .clicked()
            .then(|| Action::OpenPage(page.to_owned()))
    })
}
