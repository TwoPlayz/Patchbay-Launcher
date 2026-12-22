//! Whether the chosen instance can be played, what stops it, and what the running game says.

use super::Screen;
use crate::app::{Action, App};
use crate::backend::{NewerFiles, is_about_mods, is_obstacle};
use crate::icons::Icon;
use crate::platform::Seen;
use crate::theme;
use crate::widgets::{Button, card, muted, problem_card, prose, section, sentence};
use eframe::egui::{self, Align, Color32, RichText, Sense, Ui, Vec2};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::launch::{ModState, Phase};

impl App {
    pub(crate) fn is_busy(&self) -> bool {
        self.is_running || self.is_live()
    }

    pub(crate) fn can_play(&self) -> bool {
        let can_start = |examined: &crate::backend::Examined| examined.can_start();
        !self.is_busy() && !self.is_switching && self.examined.as_ref().is_some_and(can_start)
    }

    /// Whether the game was started with this instance from here and still runs.
    pub(crate) fn is_playing(&self, instance: &str) -> bool {
        self.is_live() && self.playing.as_deref() == Some(instance)
    }

    /// Whether the game that runs belongs to the shown instance, or to none.
    fn can_stop(&self) -> bool {
        let is_shown = || {
            self.shown_instance()
                .is_some_and(|shown| self.is_playing(&shown.name))
        };
        if self.is_live() {
            is_shown()
        } else {
            self.is_running
        }
    }

    /// Play, and Stop in the same place while the game runs.
    pub(crate) fn play_button(&mut self, ui: &mut Ui, shape: fn(Button) -> Button) {
        if self.can_stop() {
            let text = if self.is_stopping { "Stopping" } else { "Stop" };
            let button = shape(Button::new(text).icon(Icon::Stop).danger());
            let button = ui
                .add_enabled(!self.is_stopping, button)
                .on_hover_text("Closes the game. If it does not react, Patchbay ends it.");
            if button.clicked() {
                self.actions.push(Action::Stop);
            }
        } else {
            let button = shape(Button::new("Play").icon(Icon::Play).primary());
            if ui.add_enabled(self.can_play(), button).clicked() {
                self.actions.push(Action::Play);
            }
        }
    }

    /// For places where Play is not a button that can be grey.
    pub(crate) fn play_or_explain(&mut self) {
        if self.is_switching || self.examined.is_none() {
            // The instance was chosen just now.
            self.plays_soon = true;
        } else if self.can_play() {
            self.actions.push(Action::Play);
        } else if !self.is_busy() {
            self.show_trouble = true;
            self.actions.push(Action::Open(Screen::Instances));
        }
    }

    /// One line with a light.
    pub(crate) fn state_line(&self, ui: &mut Ui) {
        let (color, text) = self.state();
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(12.0, 20.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 5.0, color);
            muted(ui, text);
        });
    }

    fn state(&self) -> (Color32, String) {
        if self.is_stopping {
            return (theme::ACCENT, "The game is closing".to_owned());
        }
        if let Some(session) = self.session.as_ref().filter(|session| !session.is_over()) {
            let shown = self.shown_instance();
            let other = self.playing.as_ref();
            let other = other.filter(|name| shown.is_none_or(|shown| shown.name != **name));
            if let Some(other) = other {
                let text = format!("The game is running with \u{201c}{other}\u{201d}");
                return (theme::INFO, text);
            }
            let (color, text) = match session.phase {
                Phase::Waiting if self.is_running => (theme::ACCENT, "The game is starting"),
                Phase::Waiting => (theme::ACCENT, "Waiting for Steam to start the game"),
                Phase::Starting => (theme::ACCENT, "The game is loading your mods"),
                Phase::Failed => (theme::BAD, "The game runs, but without mods"),
                _ => (theme::GOOD, "The game is running with your mods"),
            };
            return (color, text.to_owned());
        }
        let (color, text) = match &self.examined {
            _ if self.is_running => (theme::INFO, "The game is running already"),
            _ if self.is_switching => (theme::MUTED, "Checking your mods"),
            None => (theme::MUTED, "Checking your mods"),
            Some(examined) if examined.can_start() => {
                let is_new = examined.problems.iter().any(Diagnostic::is_error);
                let has_mods = self
                    .library
                    .as_ref()
                    .is_some_and(|l| l.current.has_mods_on());
                let text = match (is_new, has_mods) {
                    (true, _) => "Ready. The game opens and closes once before it really starts",
                    (_, true) => "Ready",
                    _ => "Ready. No mod is on, but you can get some in a party",
                };
                (theme::GOOD, text)
            }
            Some(_) => (theme::BAD, "Something has to be solved first"),
        };
        (color, text.to_owned())
    }

    /// Everything the player should know before or after playing, if there is anything.
    pub(crate) fn trouble(&mut self, ui: &mut Ui) {
        if self.is_switching {
            return;
        }
        self.running_game(ui);
        self.problems(ui);
    }

    fn running_game(&mut self, ui: &mut Ui) {
        let Some(session) = &self.session else { return };
        if self.playing != self.instance_name() {
            return;
        }
        let mut opens_log = false;
        let mut log_button = |ui: &mut Ui| {
            let button = Button::new("Open the log").icon(Icon::Log);
            opens_log |= ui.add(button).clicked();
        };
        if session.phase == Phase::Waiting && !self.is_running {
            card(ui, |ui| {
                muted(
                    ui,
                    "If the game does not appear, look for a message in the window of Steam: a login, \
                     an update or a question. If you closed it, the game will not start: press Stop.",
                );
            });
            ui.add_space(8.0);
        }
        let is_silent = session.status.is_none();
        let is_without_mods = session.phase == Phase::Failed
            || session.is_over() && (is_silent || session.reason.is_some());
        // The errors of the session are the reason then.
        let failures = if is_without_mods {
            Vec::new()
        } else {
            failures(session)
        };
        if is_without_mods {
            card(ui, |ui| {
                section(ui, no_mods_title(session.phase));
                match &session.reason {
                    Some(reason) => {
                        // More lines say where in the code it happened. They are in the log.
                        let reason = reason.lines().take(2).collect::<Vec<_>>().join("\n");
                        prose(ui, &sentence(&reason), theme::body(15.0), theme::TEXT);
                    }
                    None if is_silent => {
                        muted(
                            ui,
                            "The game started without Patchbay. That is normal if you started it in \
                             Steam yourself: press Play here instead.",
                        );
                    }
                    None => {}
                }
                muted(ui, "None of your mods caused this.");
                muted(
                    ui,
                    if is_silent {
                        "A virus scanner may have taken away a file of Patchbay: look at its history."
                    } else {
                        "This can happen after an update of the game. Then you need a newer Patchbay."
                    },
                );
                log_button(ui);
            });
            ui.add_space(8.0);
        } else if session.phase == Phase::Crashed {
            card(ui, |ui| {
                section(ui, "The game ended unexpectedly");
                ui.label(
                    "The log may say why. If it happens again, switch off half of your mods and try \
                     again: that finds the one that causes it quickly.",
                );
                log_button(ui);
            });
            ui.add_space(8.0);
        }
        if !failures.is_empty() {
            card(ui, |ui| {
                section(ui, "Mods report problems");
                for (source, text) in &failures {
                    ui.horizontal_top(|ui| {
                        let (rect, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                        Icon::Warning.paint(ui.painter(), rect, theme::BAD);
                        ui.vertical(|ui| {
                            ui.label(RichText::new(*source).font(theme::title(15.0)));
                            let first = text.lines().next().unwrap_or_default();
                            prose(ui, first, theme::body(14.0), theme::MUTED);
                        });
                    });
                }
                log_button(ui);
            });
            ui.add_space(8.0);
        }
        if opens_log {
            self.actions.push(Action::Open(Screen::Log));
        }
    }

    fn problems(&mut self, ui: &mut Ui) {
        let Some(examined) = &self.examined else {
            return;
        };
        // That the game was not analysed yet is solved by Play. The line below the button says so.
        let is_shown = |problem: &&Diagnostic| !problem.is_error() || is_obstacle(problem);
        let shown: Vec<_> = examined.problems.iter().filter(is_shown).collect();
        let is_wanted = std::mem::take(&mut self.show_trouble);
        if shown.is_empty() {
            return;
        }
        let head = ui.horizontal(|ui| {
            section(ui, "Before you start");
            if self.is_examining {
                ui.add(egui::Spinner::new().size(16.0).color(theme::ACCENT));
            } else if ui
                .add(
                    Button::new("Check again")
                        .icon(Icon::Refresh)
                        .quiet()
                        .small(),
                )
                .clicked()
            {
                self.actions.push(Action::Examine);
            }
        });
        if is_wanted {
            ui.scroll_to_rect(head.response.rect, Some(Align::TOP));
        }
        let mut act = None;
        for problem in shown {
            problem_card(ui, problem, |ui| {
                if let Some((text, action)) = fix(problem, &examined.newer)
                    // It is no help to somebody who is there.
                    && !matches!(&action, Action::Open(screen) if *screen == self.screen)
                    && ui.add(Button::new(text).small()).clicked()
                {
                    act = Some(action);
                }
            });
        }
        self.actions.extend(act);
        ui.add_space(8.0);
    }
}

/// What helps against a problem and can be done with one click.
fn fix(problem: &Diagnostic, newer: &NewerFiles) -> Option<(&'static str, Action)> {
    let code = problem.code;
    let is = |others: &[&'static patchbay_core::diagnostic::Code]| others.contains(&code);
    Some(if is(&[&codes::HOOK_MISSING]) {
        ("Add Patchbay to the game", Action::InstallPatchbay)
    } else if is(&[&codes::LOCK_OUTDATED, &codes::MOD_DAMAGED]) {
        ("Repair", Action::Repair)
    } else if is_about_mods(problem) && *newer == NewerFiles::Ask {
        ("Use the newer file", Action::UseNewerFiles)
    } else if is_about_mods(problem) {
        ("Open the mods", Action::Open(Screen::Mods))
    } else if is(&[&codes::REGISTRY_UNREACHABLE, &codes::REGISTRY_EXPIRED]) {
        ("Refresh the list of mods", Action::RefreshShop)
    } else if is(&[&codes::GAME_NOT_FOUND, &codes::STEAM_NOT_FOUND]) {
        ("Open the settings", Action::Open(Screen::Settings))
    } else {
        return None;
    })
}

fn no_mods_title(phase: Phase) -> &'static str {
    match phase {
        Phase::Crashed => "The game ended before your mods were loaded",
        Phase::Closed => "The game ran without your mods",
        _ => "The game runs without your mods",
    }
}

/// Mods that did not load, then other errors of the session, each source once.
fn failures(session: &Seen) -> Vec<(&str, &str)> {
    let Some(status) = &session.status else {
        return Vec::new();
    };
    let failed = status
        .mods
        .iter()
        .filter(|entry| entry.state == ModState::Failed);
    let mut found: Vec<(&str, &str)> = failed
        .map(|entry| {
            (
                entry.name.as_str(),
                entry.problem.as_deref().unwrap_or("It did not load."),
            )
        })
        .collect();
    for error in &status.errors {
        let of = status.mods.iter().find(|entry| entry.id == error.source);
        let name = of.map_or(error.source.as_str(), |entry| &entry.name);
        if !found.iter().any(|(source, _)| *source == name) {
            found.push((name, &error.text));
        }
    }
    found.truncate(6);
    found
}
