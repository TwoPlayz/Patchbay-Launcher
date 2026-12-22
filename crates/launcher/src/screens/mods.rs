//! What is installed in the chosen instance.

use super::Screen;
use crate::app::{Action, App};
use crate::backend::{InstalledMod, RegistryAddress};
use crate::icons::Icon;
use crate::widgets::{
    Button, choice, compatibility_badge, empty, focus_ring, icon_button, internet_line, line_at,
    mod_icon, muted, problem_card, side_mark, toggle, trust_badge, waiting,
};
use crate::{focus, theme};
use eframe::egui::{
    Align, Id, Layout, Popup, Rect, RichText, Sense, StrokeKind, Ui, UiBuilder, WidgetInfo,
    WidgetType, pos2, vec2,
};
use patchbay_core::launch::ModState;
use patchbay_core::registry::Compatibility;
use patchbay_core::{Manifest, Version, internet};

impl App {
    /// Mods with a newer version in the registry, and that version.
    pub(crate) fn updates(&self) -> Vec<(&InstalledMod, &Version)> {
        let (Some(shop), Some(library)) = (&self.shop, &self.library) else {
            return Vec::new();
        };
        let update = |installed| shop.update_for(installed).map(|latest| (installed, latest));
        library.mods.iter().filter_map(update).collect()
    }

    pub(crate) fn mods_screen(&mut self, ui: &mut Ui) {
        self.instance_head(ui);
        self.focused_mod = None;
        let library = self.library.clone().filter(|_| !self.is_switching);
        let Some(library) = library else {
            return match &self.library_problem {
                Some(problem) => problem_card(ui, problem, |_| {}),
                None => waiting(ui, "Looking at your mods"),
            };
        };
        self.mods_buttons(ui);
        super::scrolled(ui, |ui| {
            self.trouble(ui);
            if library.mods.is_empty() {
                let text = "This instance has no mods yet. You can also drop a .patchbay file on \
                            this window.";
                return empty(ui, Icon::Mods, "Nothing is plugged in", text, |_| {});
            }
            if RegistryAddress::of(&self.settings).is_none() {
                muted(
                    ui,
                    "No registry is set up, so Patchbay cannot tell you if a mod was withdrawn.",
                );
            }
            if self
                .session
                .as_ref()
                .is_some_and(|session| !session.is_over())
            {
                ui.colored_label(
                    theme::ACCENT,
                    "The game is running. Changes here take effect at the next start.",
                );
            }
            ui.spacing_mut().item_spacing.y = 6.0;
            for (index, installed) in library.mods.iter().enumerate() {
                self.installed_mod(ui, installed, index == 0);
            }
        });
    }

    fn mods_buttons(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let add = ui.add(Button::new("Add mods").icon(Icon::Plus).primary());
            focus::start(&add);
            if add.clicked() {
                self.actions.push(Action::Open(Screen::Browse));
            }
            let file = ui.add(Button::new("Add a file").icon(Icon::Folder));
            Popup::menu(&file).show(|ui| {
                if choice(ui, false, "A .patchbay file \u{2026}") {
                    self.actions.push(Action::PickLocal { is_folder: false });
                }
                if choice(ui, false, "The folder of a mod you are making \u{2026}") {
                    self.actions.push(Action::PickLocal { is_folder: true });
                }
            });
            let updates = self.updates().len();
            if updates > 0 {
                let text = format!("Update all ({updates})");
                if ui.add(Button::new(&text).icon(Icon::Download)).clicked() {
                    self.actions.push(Action::UpdateAll);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(16.0);
                if let Some(instance) = self.shown_instance() {
                    let text = RichText::new(super::instance::mods_on(instance));
                    ui.label(text.color(theme::MUTED));
                }
            });
        });
        ui.add_space(2.0);
    }

    /// The row opens the page of the mod. What is on it works for itself.
    fn installed_mod(&mut self, ui: &mut Ui, installed: &InstalledMod, is_first: bool) {
        const LINE: f32 = 21.0;
        let id = &installed.locked.id;
        let name = installed.name();
        let is_on = installed.locked.enabled;
        let hosts = installed.manifest.as_ref().map(Manifest::hosts);
        let internet = hosts.and_then(internet::describe);
        let lines = if internet.is_some() { 3.0 } else { 2.0 };
        let size = vec2(ui.available_width(), 20.0 + lines * LINE);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
        if is_first {
            focus::start(&response);
        }
        if !ui.is_rect_visible(rect) {
            focus::follow(&response);
        }
        let is_hot = response.hovered() || response.has_focus();
        let fill = if is_hot { theme::RAISED } else { theme::PANEL };
        let edge = theme::stroke(1.0, if is_hot { theme::EDGE } else { theme::LINE });
        ui.painter()
            .rect(rect, theme::CARD_CORNER, fill, edge, StrokeKind::Inside);
        focus_ring(ui, rect, theme::CARD_CORNER, &response);
        let mut has_focus = response.has_focus();

        // From the left: the switch and the picture.
        let middle = rect.center().y;
        let place = Rect::from_center_size(pos2(rect.left() + 35.0, middle), vec2(42.0, 24.0));
        let mut left = ui.new_child(UiBuilder::new().max_rect(place));
        has_focus |= self.mod_switch(&mut left, installed);
        let place = Rect::from_center_size(pos2(rect.left() + 88.0, middle), vec2(42.0, 42.0));
        let mut left = ui.new_child(UiBuilder::new().max_rect(place));
        let texture = self.images.of_mod(id, self.library.as_deref(), None);
        mod_icon(&mut left, texture, id.as_str(), 42.0);
        self.light(ui, installed, place);

        // From the right: what can be done with it.
        let room = rect.shrink2(vec2(10.0, 0.0));
        let layout = Layout::right_to_left(Align::Center);
        let mut right = ui.new_child(UiBuilder::new().max_rect(room).layout(layout));
        right.spacing_mut().item_spacing.x = 4.0;
        has_focus |= self.mod_menu(&mut right, installed);
        let update = self
            .shop
            .as_ref()
            .and_then(|shop| shop.update_for(installed));
        if let Some(version) = update.cloned() {
            let text = format!("Update to {version}");
            let button = right.add(Button::new(&text).icon(Icon::Download));
            has_focus |= button.has_focus();
            if button.clicked() {
                self.actions.push(Action::Update(id.clone()));
            }
        }
        let end = right.min_rect().left() - 12.0;

        // In between what it is.
        let top = pos2(rect.left() + 122.0, middle - lines * LINE / 2.0);
        let line = |number: f32| {
            Rect::from_min_max(
                top + vec2(0.0, number * LINE),
                pos2(end.max(top.x + 40.0), top.y + (number + 1.0) * LINE),
            )
        };
        let layout = Layout::left_to_right(Align::Center);
        let mut head = ui.new_child(UiBuilder::new().max_rect(line(0.0)).layout(layout));
        self.mod_head(&mut head, installed);
        let font = theme::body(14.0);
        line_at(
            ui,
            line(1.0),
            &about(installed),
            font,
            theme::MUTED,
            Align::Min,
        );
        if let Some(internet) = internet {
            let mut last = ui.new_child(UiBuilder::new().max_rect(line(2.0)));
            internet_line(&mut last, &internet);
        }

        if response.clicked() {
            self.actions.push(Action::OpenMod(id.clone()));
        }
        if has_focus && installed.wanted.is_some() {
            self.focused_mod = Some((id.clone(), is_on));
        }
    }

    fn mod_head(&self, ui: &mut Ui, installed: &InstalledMod) {
        theme::compact(ui);
        ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect().expand(2.0)));
        ui.spacing_mut().item_spacing.x = 8.0;
        let color = if installed.locked.enabled {
            theme::TEXT
        } else {
            theme::MUTED
        };
        let label = |ui: &mut Ui, text: RichText| {
            ui.add(eframe::egui::Label::new(text).selectable(false));
        };
        let name = RichText::new(installed.name()).font(theme::title(17.0));
        label(ui, name.color(color));
        let version = installed.locked.version.to_string();
        label(ui, RichText::new(version).color(theme::MUTED));
        if let Some(manifest) = &installed.manifest {
            side_mark(ui, manifest.side);
        }
        trust_badge(ui, installed.locked.trust);
        let build = self.build();
        let known = self.shop.as_ref().zip(build.as_ref());
        let fits = known.and_then(|(shop, build)| {
            let locked = &installed.locked;
            shop.games.checked(&locked.id, &locked.version, build)
        });
        if matches!(fits, Some(Compatibility::Broken { .. })) {
            compatibility_badge(ui, fits);
        }
    }

    /// While the game runs, how the mod does.
    fn light(&self, ui: &Ui, installed: &InstalledMod, icon: Rect) {
        if self.playing != self.instance_name() {
            return;
        }
        let id = installed.locked.id.as_str();
        let session = self.session.as_ref().filter(|session| !session.is_over());
        let status = session.and_then(|session| session.status.as_ref());
        let state = status.and_then(|status| status.mods.iter().find(|m| m.id == id));
        let Some(state) = state else { return };
        let (color, meaning) = match state.state {
            ModState::Waiting => (theme::MUTED, "is loading"),
            ModState::Loaded => (theme::GOOD, "is running"),
            ModState::Failed => (theme::BAD, "failed"),
        };
        let at = icon.right_bottom() - vec2(3.0, 3.0);
        ui.painter()
            .circle(at, 6.0, color, theme::stroke(2.0, theme::PANEL));
        let text = format!("{} {meaning}", installed.name());
        let place = Rect::from_center_size(at, vec2(14.0, 14.0));
        let light = ui.interact(place, Id::new(("light", id)), Sense::hover());
        light.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &text));
        light.on_hover_text(text);
    }

    /// Returns whether it has the focus.
    fn mod_switch(&mut self, ui: &mut Ui, installed: &InstalledMod) -> bool {
        let is_on = installed.locked.enabled;
        let name = format!("{} is on", installed.name());
        // What only others need goes on and off with them.
        let can_switch = installed.wanted.is_some();
        let switch = ui
            .add_enabled_ui(can_switch, |ui| toggle(ui, is_on, &name))
            .inner;
        let has_focus = switch.has_focus();
        let needed = format!("Needed by {}", installed.needed_by.join(", "));
        if switch.on_disabled_hover_text(needed).clicked() {
            self.actions
                .push(Action::Enable(installed.locked.id.clone(), !is_on));
        }
        has_focus
    }

    /// Returns whether something in it has the focus.
    fn mod_menu(&mut self, ui: &mut Ui, installed: &InstalledMod) -> bool {
        let id = &installed.locked.id;
        let can_remove = installed.wanted.is_some();
        let trash = ui.add_enabled_ui(can_remove, |ui| icon_button(ui, Icon::Trash, "Remove"));
        let trash = trash.inner;
        if trash.clicked() {
            self.actions.push(Action::Remove(id.clone()));
        }
        let folder = ui.add_enabled_ui(installed.data.is_some(), |ui| {
            let name = if installed.data.is_some() {
                "Open the folder with its settings and saves"
            } else {
                "It has no settings or saves yet"
            };
            icon_button(ui, Icon::Folder, name)
        });
        let folder = folder.inner;
        if folder.clicked()
            && let Some(data) = &installed.data
        {
            self.actions.push(Action::OpenFolder(data.clone()));
        }
        trash.has_focus() || folder.has_focus()
    }
}

/// The most useful thing to know about it in one line.
fn about(installed: &InstalledMod) -> String {
    let wanted = installed.wanted.as_ref();
    if wanted.is_none() {
        return format!("Here because {} needs it", installed.needed_by.join(", "));
    }
    let Some(manifest) = &installed.manifest else {
        return "Its files are missing.".to_owned();
    };
    if let Some(local) = wanted.and_then(|wanted| wanted.local.as_ref()) {
        return format!("From {}", local.display());
    }
    manifest.description.clone()
}
