//! The first start: what Patchbay does to the game, what mods can do, what changes when playing.

use crate::app::{Action, App};
use crate::icons::Icon;
use crate::widgets::{Button, muted, prose};
use crate::{focus, logo, theme};
use eframe::egui::{
    Align, CentralPanel, Context, Frame, Layout, Margin, Rect, RichText, ScrollArea, Sense, Ui,
    Vec2, pos2, vec2,
};

struct Step {
    title: &'static str,
    text: &'static str,
    points: &'static [(Icon, &'static str)],
}

const STEPS: [Step; 3] = [
    Step {
        title: "Two files next to your game",
        text: "To start the game with mods, Patchbay adds `version.dll` and `patchbay.ini` to the \
               game folder.",
        points: &[
            (Icon::Check, "No file of the game is changed."),
            (
                Icon::Check,
                "A normal start from Steam stays the unchanged game.",
            ),
            (
                Icon::Check,
                "One click in the settings removes both files again.",
            ),
        ],
    },
    Step {
        title: "Mods stay in the game",
        text: "Mods run in a sandbox. They can change the game, but they cannot open your files or \
               start programs. Patchbay reads the code of every mod for that before the game \
               starts. No check is perfect, so install mods from people you trust.",
        points: &[
            (
                Icon::Warning,
                "Before you install, you see which sites on the internet a mod uses.",
            ),
            (
                Icon::Person,
                "Reviewed: a person has read this version. The safest choice.",
            ),
            (
                Icon::Check,
                "Checked: only the automatic checks looked at it.",
            ),
        ],
    },
    Step {
        title: "Fair for everybody",
        text: "Playing with mods is about fun, not about rankings.",
        points: &[
            (
                Icon::People,
                "Parties and invitations with friends work as always.",
            ),
            (
                Icon::Folder,
                "Your scores are saved on this computer. Patchbay blocks the game's score upload.",
            ),
            (
                Icon::Cross,
                "No achievements. Patchbay switches off the search for strangers.",
            ),
        ],
    },
];

impl App {
    pub(crate) fn show_welcome(&mut self, context: &Context) {
        let step = self.welcome.unwrap_or_default().min(STEPS.len() - 1);
        CentralPanel::default()
            .frame(Frame::new().fill(theme::BACKGROUND))
            .show(context, |ui| {
                let room = ui.max_rect();
                let size = vec2(
                    room.width().min(680.0) - 40.0,
                    room.height().min(560.0) - 20.0,
                );
                let place = Rect::from_center_size(room.center(), size);
                ui.scope_builder(eframe::egui::UiBuilder::new().max_rect(place), |ui| {
                    Frame::new()
                        .fill(theme::PANEL)
                        .stroke(theme::stroke(1.0, theme::LINE))
                        .corner_radius(theme::CARD_CORNER)
                        .inner_margin(Margin::same(32))
                        .show(ui, |ui| {
                            ui.set_min_size(size - vec2(64.0, 64.0));
                            self.welcome_step(ui, step);
                        });
                });
            });
    }

    fn welcome_step(&mut self, ui: &mut Ui, number: usize) {
        let step = &STEPS[number];
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(44.0), Sense::hover());
            logo::paint(ui.painter(), rect);
            ui.add_space(6.0);
            ui.label(
                RichText::new("Welcome to Patchbay")
                    .font(theme::title(18.0))
                    .color(theme::MUTED),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                progress(ui, number)
            });
        });
        ui.add_space(18.0);
        let height = ui.available_height() - 62.0;
        let area = ScrollArea::vertical().max_height(height).auto_shrink(false);
        focus::scroll(ui, area, |ui| {
            ui.label(RichText::new(step.title).font(theme::title(29.0)));
            ui.add_space(4.0);
            prose(ui, step.text, theme::body(17.0), theme::TEXT);
            ui.add_space(12.0);
            for (icon, text) in step.points {
                ui.horizontal_top(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                    icon.paint(ui.painter(), rect.shrink(1.0), theme::ACCENT);
                    ui.add_space(4.0);
                    prose(ui, text, theme::body(16.0), theme::TEXT);
                });
                ui.add_space(4.0);
            }
        });
        let is_last = number + 1 == STEPS.len();
        let game = self
            .examined
            .as_ref()
            .map(|examined| examined.game.as_ref());
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            ui.horizontal(|ui| {
                if number > 0
                    && ui
                        .add(Button::new("Back").icon(Icon::Back).quiet())
                        .clicked()
                {
                    self.welcome = Some(number - 1);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !is_last {
                        let next = ui.add(Button::new("Continue").primary());
                        focus::start(&next);
                        if next.clicked() {
                            self.welcome = Some(number + 1);
                        }
                        return;
                    }
                    let has_game = matches!(game, Some(Some(_)));
                    let add = Button::new("Add Patchbay to the game").primary();
                    let add = ui.add_enabled(has_game, add);
                    let later = ui.add(Button::new("Not now"));
                    focus::start(if has_game { &add } else { &later });
                    if add.clicked() {
                        self.actions.push(Action::FinishWelcome { install: true });
                    }
                    if later.clicked() {
                        self.actions.push(Action::FinishWelcome { install: false });
                    }
                });
            });
            if is_last {
                let text = match game {
                    None => "Looking for the game \u{2026}".to_owned(),
                    Some(None) => {
                        "STAGE TOUR was not found. You can look around and add Patchbay later."
                            .to_owned()
                    }
                    Some(Some(game)) => format!("Found in {}", game.game.folder.display()),
                };
                muted(ui, text);
            }
        });
    }
}

/// Three jacks, with a cable as far as the player has come.
fn progress(ui: &mut Ui, number: usize) {
    let (rect, _) = ui.allocate_exact_size(vec2(104.0, 24.0), Sense::hover());
    let at = |step: usize| pos2(rect.left() + 12.0 + step as f32 * 38.0, rect.center().y);
    ui.painter()
        .line_segment([at(0), at(number)], theme::stroke(4.0, theme::ACCENT));
    for step in 0..STEPS.len() {
        let (fill, edge) = if step <= number {
            (theme::ACCENT, theme::ACCENT)
        } else {
            (theme::PANEL, theme::EDGE)
        };
        ui.painter()
            .circle(at(step), 7.0, fill, theme::stroke(2.0, edge));
    }
}
