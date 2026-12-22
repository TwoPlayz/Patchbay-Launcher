//! All instances, and everything that can be done with the chosen one next to them.

use super::Screen;
use super::instance::{mods_on, picture};
use crate::app::{Action, App};
use crate::backend::{Library, Overview};
use crate::dialogs::{Dialog, NameFor};
use crate::icons::Icon;
use crate::widgets::{
    Button, count, focus_ring, header, line_at, muted, problem_card, sentence, waiting,
};
use crate::{focus, theme};
use eframe::egui::{
    self, Align, Context, Frame, Key, Margin, Rect, RichText, ScrollArea, Sense, SidePanel,
    StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

/// How wide the part about the chosen instance is.
pub const PANEL: f32 = 292.0;

impl App {
    pub(crate) fn instances_screen(&mut self, ui: &mut Ui) {
        header(ui, "Instances", |ui| {
            ui.add_space(16.0);
            if ui
                .add(Button::new("New instance").icon(Icon::Plus))
                .clicked()
            {
                self.ask_name(NameFor::Create, "new");
            }
            if ui.add(Button::new("Import").icon(Icon::Download)).clicked() {
                self.actions
                    .push(Action::Ask(Dialog::Import(String::new())));
            }
        });
        let Some(library) = self.library.clone() else {
            return match &self.library_problem {
                Some(problem) => problem_card(ui, problem, |_| {}),
                None => waiting(ui, "Looking at your instances"),
            };
        };
        self.focused_tile = None;
        super::scrolled(ui, |ui| {
            if library.instances.len() == 1 {
                muted(
                    ui,
                    "Keep different sets of mods apart, each with its own settings and saves. The \
                     game itself is installed only once.",
                );
                ui.add_space(4.0);
            }
            self.tiles(ui, &library);
            self.trouble(ui);
        });
    }

    fn tiles(&mut self, ui: &mut Ui, library: &Library) {
        const GAP: f32 = 12.0;
        let width = ui.available_width();
        let columns = ((width + GAP) / (150.0 + GAP)).floor().max(1.0);
        let room = (width - GAP * (columns - 1.0)) / columns;
        let size = vec2(room.min(190.0), 158.0);
        let chosen = self.shown_instance().map(|instance| instance.name.clone());
        ui.spacing_mut().item_spacing = Vec2::splat(GAP);
        for row in library.instances.chunks(columns as usize) {
            ui.horizontal(|ui| {
                for instance in row {
                    let is_chosen = chosen.as_ref() == Some(&instance.name);
                    self.tile(ui, instance, size, is_chosen);
                }
            });
        }
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        ui.add_space(6.0);
    }

    fn tile(&mut self, ui: &mut Ui, instance: &Overview, size: Vec2, is_chosen: bool) {
        let name = &instance.name;
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let (text, color) = if instance.problem.is_some() {
            ("Cannot be read".to_owned(), theme::BAD)
        } else if self.is_playing(name) {
            ("Running".to_owned(), theme::GOOD)
        } else {
            (mods_on(instance), theme::MUTED)
        };
        response.widget_info(|| WidgetInfo {
            current_text_value: Some(text.clone()),
            ..WidgetInfo::selected(WidgetType::SelectableLabel, true, is_chosen, name)
        });
        let is_hot = response.hovered() || response.has_focus();
        let (fill, edge) = match (is_chosen, is_hot) {
            (true, _) => (theme::RAISED, theme::stroke(2.0, theme::ACCENT)),
            (_, true) => (theme::RAISED, theme::stroke(1.0, theme::EDGE)),
            _ => (theme::PANEL, theme::stroke(1.0, theme::LINE)),
        };
        ui.painter()
            .rect(rect, theme::CARD_CORNER, fill, edge, StrokeKind::Inside);
        focus_ring(ui, rect, theme::CARD_CORNER, &response);
        if is_chosen {
            focus::start(&response);
        }
        if response.has_focus() {
            self.focused_tile = Some(is_chosen);
        }
        let middle = pos2(rect.center().x, rect.top() + 56.0);
        let place = Rect::from_center_size(middle, Vec2::splat(78.0));
        picture(ui.painter(), place, name, instance.enabled);
        let line = |y: f32| {
            let middle = pos2(rect.center().x, rect.top() + y);
            Rect::from_center_size(middle, vec2(rect.width() - 20.0, 20.0))
        };
        let font = theme::title(16.0);
        line_at(ui, line(114.0), name, font, theme::TEXT, Align::Center);
        line_at(
            ui,
            line(136.0),
            &text,
            theme::body(13.5),
            color,
            Align::Center,
        );

        if response.clicked() {
            let is_enter = response.has_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            if instance.problem.is_some() {
                self.broken = Some(name.clone());
            } else if !is_chosen {
                self.actions.push(Action::ChooseInstance(name.clone()));
            } else if is_enter {
                self.play_or_explain();
            }
        }
        if response.double_clicked() && instance.problem.is_none() {
            self.play_or_explain();
        }
    }

    pub(crate) fn side_panel(&mut self, context: &Context) {
        let Some(instance) = self.shown_instance().cloned() else {
            return;
        };
        let frame = Frame::new().fill(theme::PANEL).inner_margin(Margin {
            left: 18,
            right: 8,
            top: 18,
            bottom: 0,
        });
        SidePanel::right("instance")
            .exact_width(PANEL)
            .resizable(false)
            .show_separator_line(false)
            .frame(frame)
            .show(context, |ui| {
                let list = ScrollArea::vertical().auto_shrink(false);
                focus::scroll(ui, list, |ui| {
                    Frame::new()
                        .inner_margin(Margin {
                            left: 3,
                            right: 10,
                            top: 3,
                            bottom: 14,
                        })
                        .show(ui, |ui| self.side_contents(ui, &instance));
                });
            });
    }

    fn side_contents(&mut self, ui: &mut Ui, instance: &Overview) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(58.0), Sense::hover());
            picture(ui.painter(), rect, &instance.name, instance.enabled);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                ui.add_space(4.0);
                let name = RichText::new(&instance.name).font(theme::title(21.0));
                ui.add(egui::Label::new(name).wrap());
                if instance.problem.is_none() {
                    muted(ui, mods_on(instance));
                }
            });
        });
        ui.add_space(8.0);
        if let Some(problem) = &instance.problem {
            ui.colored_label(theme::BAD, sentence(&problem.message));
            for help in &problem.help {
                muted(ui, sentence(help));
            }
            return self.file_actions(ui, instance);
        }
        self.play_button(ui, |button| button.big().wide());
        self.state_line(ui);
        let has_game = self
            .examined
            .as_ref()
            .is_some_and(|examined| examined.game.is_some());
        let without = Button::new("Play without mods").wide();
        let without = ui
            .add_enabled(has_game && !self.is_busy(), without)
            .on_hover_text(
                "Starts the unchanged game through Steam, exactly as if Patchbay did not exist.",
            );
        if without.clicked() {
            self.actions.push(Action::PlayWithoutMods);
        }
        ui.add_space(8.0);

        ui.spacing_mut().item_spacing.y = 2.0;
        let updates = self.updates().len();
        let manage = match updates {
            0 => "Manage mods".to_owned(),
            _ => format!("Manage mods ({})", count(updates, "update", "updates")),
        };
        for (icon, text, screen) in [
            (Icon::Mods, manage.as_str(), Screen::Mods),
            (Icon::Log, "Open the log", Screen::Log),
        ] {
            if ui.add(Button::new(text).icon(icon).entry()).clicked() {
                self.actions.push(Action::Open(screen));
            }
        }
        self.file_actions(ui, instance);
    }

    /// What is about the instance as a whole.
    fn file_actions(&mut self, ui: &mut Ui, instance: &Overview) {
        let name = &instance.name;
        let is_readable = instance.problem.is_none();
        let is_playing = self.is_playing(name);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.add_space(6.0);
        let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().rect_filled(line, 0.0, theme::LINE);
        ui.add_space(6.0);
        const STOP_FIRST: &str = "The game is running with it. Stop the game first";
        let entry =
            |ui: &mut Ui, icon, text| ui.add(Button::new(text).icon(icon).entry()).clicked();
        if entry(ui, Icon::Folder, "Open the folder") {
            let folder = self.backend.home.instances().join(name);
            self.actions.push(Action::OpenFolder(folder));
        }
        if is_readable {
            let rename = Button::new("Rename").icon(Icon::Pencil).entry();
            let rename = ui
                .add_enabled(!is_playing, rename)
                .on_disabled_hover_text(STOP_FIRST);
            if rename.clicked() {
                self.ask_name(NameFor::Rename(name.clone()), name);
            }
            if entry(ui, Icon::Copy, "Duplicate") {
                self.ask_name(NameFor::Duplicate(name.clone()), name);
            }
            if entry(ui, Icon::External, "Share as text or file") {
                self.actions.push(Action::ShareInstance(name.clone()));
            }
        }
        let is_last = self
            .library
            .as_ref()
            .is_some_and(|library| library.instances.len() < 2);
        let delete = Button::new("Delete").icon(Icon::Trash).entry();
        let delete = ui
            .add_enabled(!is_last && !is_playing, delete)
            .on_disabled_hover_text(if is_playing {
                STOP_FIRST
            } else {
                "The last instance cannot be deleted"
            });
        if delete.clicked() {
            self.actions
                .push(Action::Ask(Dialog::DeleteInstance(name.clone())));
        }
    }
}
