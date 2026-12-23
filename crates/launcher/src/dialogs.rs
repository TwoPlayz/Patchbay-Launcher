//! Questions and messages in front of everything else.

mod update;

use crate::app::{Action, App};
use crate::icons::Icon;
use crate::screens::{Screen, instances::PANEL};
use crate::updates::Offer;
use crate::widgets::{
    Button, card, count, framed, internet_line, mod_icon, muted, problem_card, prose, sentence,
    side_badge, size, trust_badge,
};
use crate::{focus, theme};
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::{
    self, Align, Align2, Area, Context, Frame, Id, Key, Layout, Margin, Modal, Modifiers, Order,
    Response, RichText, ScrollArea, TextEdit, Ui, vec2,
};
use patchbay_core::ModId;
use patchbay_core::diagnostic::Diagnostic;
use patchbay_core::instance::{Planned, Step, StepKind, check_name};
use patchbay_core::registry::Trust;
use patchbay_core::sandbox;
use std::time::Duration;

const NOTICE_TIME: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub enum Dialog {
    Confirm(Box<Confirm>),
    Name(Name),
    DeleteInstance(String),
    RemovePatchbay,
    /// A set of mods as text.
    Import(String),
    Share {
        title: String,
        text: String,
        missing: Vec<ModId>,
    },
    Problems {
        title: String,
        problems: Vec<Diagnostic>,
    },
    /// A newer Patchbay.
    Update {
        offer: Offer,
        /// Nobody has clicked on anything to see it.
        by_itself: bool,
    },
    UpdateFailed {
        problem: Diagnostic,
        /// Where the player can get it without us.
        page: String,
    },
}

impl Dialog {
    /// egui remembers sizes by id: with one id for all, a dialog would first have the size of the
    /// one before and jump until it fits.
    pub fn id(&self) -> Id {
        Id::new(("dialog", std::mem::discriminant(self)))
    }
}

/// Changes that were worked out and wait for the player's yes.
#[derive(Debug)]
pub struct Confirm {
    pub title: String,
    pub instance: String,
    /// Missing until the plan is ready, which is before this is shown.
    pub planned: Option<Planned>,
    pub is_from_link: bool,
    /// Created together with the change, so nothing is left after a no.
    pub is_new_instance: bool,
}

#[derive(Debug)]
pub struct Name {
    pub purpose: NameFor,
    pub text: String,
    /// Puts the cursor into the field once.
    pub is_new: bool,
}

#[derive(Debug, Clone)]
pub enum NameFor {
    Create,
    Rename(String),
    Duplicate(String),
}

/// What becomes of a dialog after a frame.
enum Next {
    Stay,
    Close,
    /// Yes to a [`Confirm`].
    Accept,
    Do(Action),
}

impl From<Action> for Next {
    fn from(action: Action) -> Self {
        Self::Do(action)
    }
}

impl App {
    pub(crate) fn show_dialog(&mut self, context: &Context) {
        let Some(mut dialog) = self.dialog.take() else {
            return;
        };
        let room = context.content_rect().size() - vec2(60.0, 60.0);
        let width = match &dialog {
            Dialog::Confirm(_) | Dialog::Problems { .. } | Dialog::Share { .. } => 640.0,
            Dialog::Import(_) | Dialog::Update { .. } | Dialog::UpdateFailed { .. } => 580.0,
            _ => 460.0,
        };
        let mut next = Next::Stay;
        let modal = Modal::new(dialog.id());
        let modal = modal.frame(window(context)).show(context, |ui| {
            ui.set_width(f32::min(width, room.x));
            // Room for the title above and the buttons below.
            let height = room.y - 190.0;
            next = match &mut dialog {
                Dialog::Confirm(confirm) => self.confirm_dialog(ui, confirm, height),
                Dialog::Name(name) => name_dialog(ui, name),
                Dialog::DeleteInstance(name) => delete_dialog(ui, name),
                Dialog::RemovePatchbay => remove_dialog(ui),
                Dialog::Import(text) => import_dialog(ui, text, height),
                Dialog::Share {
                    title,
                    text,
                    missing,
                } => share_dialog(ui, title, text, missing, height),
                Dialog::Problems { title, problems } => {
                    problems_dialog(ui, title, problems, height)
                }
                Dialog::Update { offer, by_itself } => {
                    update::offer_dialog(ui, offer, *by_itself, self.is_busy(), height)
                }
                Dialog::UpdateFailed { problem, page } => {
                    update::failed_dialog(ui, problem, page, height)
                }
            };
        });
        // A click beside it was meant for what was there before it appeared.
        let is_missed = matches!(dialog, Dialog::Update { by_itself, .. } if by_itself)
            && modal.backdrop_response.clicked();
        if modal.should_close() && !is_missed && matches!(next, Next::Stay) {
            next = Next::Close;
        }
        match (next, dialog) {
            (Next::Stay, dialog) => self.dialog = Some(dialog),
            (Next::Accept, Dialog::Confirm(confirm)) => self.actions.push(Action::Apply(confirm)),
            (Next::Do(action), _) => self.actions.push(action),
            (Next::Accept | Next::Close, _) => {}
        }
    }

    fn confirm_dialog(&mut self, ui: &mut Ui, confirm: &Confirm, height: f32) -> Next {
        let Some(planned) = &confirm.planned else {
            return Next::Close;
        };
        title(ui, &confirm.title);
        let list = ScrollArea::vertical().max_height(height);
        focus::scroll(ui, list, |ui| {
            if confirm.is_from_link {
                let edge = theme::stroke(1.0, theme::ACCENT);
                framed(ui, theme::BACKGROUND, edge, |ui| {
                    ui.label(
                        "A patchbay:// link from a website or another program asked for this. \
                         Continue only if you wanted it.",
                    );
                });
            }
            if !confirm.is_new_instance {
                let changes = count(planned.steps.len(), "change", "changes");
                muted(
                    ui,
                    format!(
                        "{changes} in the instance \u{201c}{}\u{201d}",
                        confirm.instance
                    ),
                );
            }
            for step in &planned.steps {
                card(ui, |ui| self.step(ui, step));
            }
            if planned.steps.is_empty() {
                muted(ui, "It contains no mods.");
            }
            for note in &planned.notes {
                prose(
                    ui,
                    &sentence(&note.message),
                    theme::body(14.0),
                    theme::MUTED,
                );
            }
            let is_new_code = planned
                .steps
                .iter()
                .any(|step| matches!(step.kind, StepKind::Install(_) | StepKind::Replace { .. }));
            if is_new_code {
                muted(ui, sandbox::FOR_PLAYERS);
            }
        });
        let (text, is_danger) = verb(planned);
        let text = if planned.download_size > 0 {
            format!("{text} ({})", size(planned.download_size))
        } else {
            text.to_owned()
        };
        buttons(ui, "Cancel", |ui| {
            let button = Button::new(&text);
            let button = if is_danger {
                button.danger()
            } else {
                button.primary()
            };
            let button = ui.add(button);
            if !is_danger && !confirm.is_from_link {
                focus::start(&button);
            }
            button.clicked().then_some(Next::Accept)
        })
    }

    fn step(&mut self, ui: &mut Ui, step: &Step) {
        ui.horizontal_top(|ui| {
            let texture =
                self.images
                    .of_mod(&step.id, self.library.as_deref(), self.shop.as_deref());
            mod_icon(ui, texture, step.id.as_str(), 44.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                theme::compact(ui);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&step.name).font(theme::title(16.0)));
                    let (text, color) = match &step.kind {
                        StepKind::Install(version) => (format!("install {version}"), theme::GOOD),
                        StepKind::Replace { from, to } if from == to => {
                            let how = match step.trust {
                                Trust::Local => "built again",
                                _ => "from the registry instead of this computer",
                            };
                            (format!("{to}, {how}"), theme::INFO)
                        }
                        StepKind::Replace { from, to } if from < to => {
                            (format!("update {from} \u{2192} {to}"), theme::INFO)
                        }
                        StepKind::Replace { from, to } => {
                            (format!("go back {from} \u{2192} {to}"), theme::ACCENT)
                        }
                        StepKind::Reinstall(version) => (format!("repair {version}"), theme::INFO),
                        StepKind::Remove(version) => (format!("remove {version}"), theme::BAD),
                        StepKind::Enable => ("switch on".to_owned(), theme::GOOD),
                        StepKind::Disable => ("switch off".to_owned(), theme::MUTED),
                    };
                    ui.colored_label(color, text);
                });
                if !step.needed_by.is_empty() {
                    muted(ui, format!("Needed by {}", step.needed_by.join(", ")));
                }
                if step.kind.brings_files() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        trust_badge(ui, step.trust);
                        side_badge(ui, step.side);
                    });
                    if let Some(internet) = step.internet() {
                        internet_line(ui, &internet);
                    }
                }
            });
        });
    }

    /// What the player waits for, with a way out.
    pub(crate) fn show_progress(&mut self, context: &Context) {
        let Some(job) = self.jobs.shown() else { return };
        Modal::new(Id::new("progress"))
            .frame(window(context))
            .show(context, |ui| {
                ui.set_width(440.0);
                title(ui, job.title.as_deref().unwrap_or_default());
                let state = job.state();
                let what = if job.is_cancelled() {
                    "Stopping \u{2026}"
                } else {
                    &state.what
                };
                muted(ui, if what.is_empty() { "\u{2026}" } else { what });
                let bar = match state.total.filter(|total| *total > 0) {
                    Some(total) => {
                        let text = format!("{} of {}", size(state.done), size(total));
                        let text = RichText::new(text).color(theme::TEXT);
                        egui::ProgressBar::new(state.done as f32 / total as f32).text(text)
                    }
                    // Without an end in sight the bar only shows that something happens.
                    None => {
                        let time = ui.input(|input| input.time) as f32;
                        context.request_repaint_after(Duration::from_millis(50));
                        egui::ProgressBar::new((time * 0.4).fract())
                    }
                };
                ui.add(
                    bar.fill(theme::ACCENT.gamma_multiply(0.55))
                        .corner_radius(theme::CORNER),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let button = Button::new("Cancel");
                    let button = ui.add_enabled(!job.is_cancelled(), button);
                    focus::start(&button);
                    let is_escape =
                        ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
                    if button.clicked() || is_escape {
                        job.cancel();
                    }
                });
            });
    }

    pub(crate) fn show_notices(&mut self, context: &Context) {
        self.notices
            .retain(|(since, _)| since.elapsed() < NOTICE_TIME);
        if self.notices.is_empty() {
            return;
        }
        context.request_repaint_after(Duration::from_millis(250));
        // They take the clicks on what is behind them. In the middle, that is only text, and a
        // dialog is in front of them.
        let is_home = self.screen == Screen::Instances && self.page.is_none();
        let (corner, align, side) = if self.dialog.is_some() {
            (Align2::RIGHT_BOTTOM, Align::Max, -20.0)
        } else if is_home {
            (Align2::CENTER_BOTTOM, Align::Center, -PANEL / 2.0)
        } else {
            (Align2::CENTER_BOTTOM, Align::Center, 0.0)
        };
        Area::new(Id::new("notices"))
            .order(Order::Middle)
            .default_width(412.0)
            .anchor(corner, vec2(side, -20.0 - self.bar_height()))
            .interactable(false)
            .show(context, |ui| {
                ui.with_layout(Layout::top_down(align), |ui| {
                    for (_, text) in &self.notices {
                        Frame::new()
                            .fill(theme::RAISED)
                            .stroke(theme::stroke(1.0, theme::GOOD))
                            .corner_radius(theme::CORNER)
                            .inner_margin(Margin::symmetric(16, 11))
                            .show(ui, |ui| {
                                ui.set_max_width(380.0);
                                ui.label(text);
                            });
                    }
                });
            });
    }
}

/// The word on the button, and whether something gets lost.
fn verb(planned: &Planned) -> (&'static str, bool) {
    let all = |matches: fn(&StepKind) -> bool| planned.steps.iter().all(|step| matches(&step.kind));
    if planned.steps.is_empty() {
        ("Create", false)
    } else if all(|kind| matches!(kind, StepKind::Remove(_))) {
        ("Remove", true)
    } else if all(|kind| matches!(kind, StepKind::Install(_))) {
        ("Install", false)
    } else if all(|kind| matches!(kind, StepKind::Replace { from, to } if from < to)) {
        ("Update", false)
    } else {
        ("Make these changes", false)
    }
}

fn window(context: &Context) -> Frame {
    Frame::window(&context.style())
}

fn title(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).font(theme::title(21.0))).wrap());
    ui.add_space(2.0);
}

/// The way out on the left, the answers on the right.
fn buttons<A: Into<Next>>(
    ui: &mut Ui,
    close: &str,
    answers: impl FnOnce(&mut Ui) -> Option<A>,
) -> Next {
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let button = ui.add(Button::new(close));
        focus::start(&button);
        let is_closed = button.clicked();
        let answer = ui
            .with_layout(Layout::right_to_left(Align::Center), answers)
            .inner;
        match answer {
            Some(answer) => answer.into(),
            None if is_closed => Next::Close,
            None => Next::Stay,
        }
    })
    .inner
}

/// So that something can be pasted without a click into the field.
fn take_keyboard(field: &Response) {
    if field.ctx.memory(|memory| memory.focused().is_none()) {
        field.request_focus();
    }
}

fn name_dialog(ui: &mut Ui, name: &mut Name) -> Next {
    let (heading, text, button) = match &name.purpose {
        NameFor::Create => (
            "New instance",
            "An instance is a set of mods with its own settings and saves. It starts empty.",
            "Create",
        ),
        NameFor::Rename(_) => (
            "Rename",
            "Mods, settings and saves stay as they are.",
            "Rename",
        ),
        NameFor::Duplicate(_) => (
            "Duplicate",
            "The copy has the same mods, settings and saves.",
            "Duplicate",
        ),
    };
    title(ui, heading);
    muted(ui, text);
    let label = ui.label("Name");
    let mut edit = TextEdit::singleline(&mut name.text)
        .desired_width(f32::INFINITY)
        .margin(Margin::symmetric(10, 8))
        .show(ui);
    let field = edit.response.labelled_by(label.id);
    focus::is_field(&field, &name.text);
    if std::mem::take(&mut name.is_new) {
        field.request_focus();
        // Typing replaces the suggestion.
        let all = CCursorRange::two(CCursor::new(0), CCursor::new(name.text.chars().count()));
        edit.state.cursor.set_char_range(Some(all));
        edit.state.store(ui.ctx(), field.id);
    }
    let problem = check_name(&name.text).err();
    // People type capitals and spaces, which only have to be written differently.
    let better: String = name.text.trim().to_lowercase().replace(' ', "-");
    let name_is_usable = problem.is_none() || check_name(&better).is_ok();
    let hint = if name.text.trim().is_empty() {
        String::new()
    } else if problem.is_none() {
        " ".to_owned()
    } else if name_is_usable {
        format!("Will be called \u{201c}{better}\u{201d}.")
    } else {
        "Use up to 64 letters from a to z, digits, - and _.".to_owned()
    };
    muted(ui, hint);
    let is_entered = field.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
    let purpose = name.purpose.clone();
    buttons(ui, "Cancel", |ui| {
        let button = ui.add_enabled(name_is_usable, Button::new(button).primary());
        if name_is_usable {
            focus::start(&button);
        }
        (name_is_usable && (button.clicked() || is_entered)).then(|| match purpose {
            NameFor::Create => Action::Create(better),
            NameFor::Rename(from) => Action::Rename(from, better),
            NameFor::Duplicate(from) => Action::Duplicate(from, better),
        })
    })
}

fn delete_dialog(ui: &mut Ui, name: &str) -> Next {
    title(ui, &format!("Delete \u{201c}{name}\u{201d}?"));
    ui.label(
        "This deletes the instance for good, together with the settings and saves of its mods. \
         Your scores in the game and your other instances are not affected.",
    );
    buttons(ui, "Keep it", |ui| {
        let button = Button::new("Delete for good").icon(Icon::Trash).danger();
        ui.add(button)
            .clicked()
            .then(|| Action::DeleteInstance(name.to_owned()))
    })
}

fn remove_dialog(ui: &mut Ui) -> Next {
    title(ui, "Remove Patchbay from the game?");
    ui.label(
        "This deletes Patchbay's own version.dll and patchbay.ini from the game folder and nothing \
         else. Your instances and mods stay, and you can add Patchbay again at any time. Until then \
         links on websites do not open Patchbay either.",
    );
    buttons(ui, "Cancel", |ui| {
        ui.add(Button::new("Remove").danger())
            .clicked()
            .then_some(Action::RemovePatchbay)
    })
}

fn import_dialog(ui: &mut Ui, text: &mut String, height: f32) -> Next {
    title(ui, "Import an instance");
    muted(
        ui,
        "Paste the text a friend sent you, or open the file. You see every mod before it is installed.",
    );
    let list = ScrollArea::vertical().max_height(height.min(260.0));
    focus::scroll(ui, list, |ui| {
        let field = ui.add(
            TextEdit::multiline(text)
                .font(egui::TextStyle::Monospace)
                .hint_text("format = 1\nname = \"...\"")
                .desired_width(f32::INFINITY)
                .desired_rows(9)
                .margin(Margin::same(10)),
        );
        focus::is_field(&field, text);
        take_keyboard(&field);
    });
    buttons(ui, "Cancel", |ui| {
        let is_empty = text.trim().is_empty();
        let next = ui.add_enabled(!is_empty, Button::new("Continue").primary());
        if !is_empty {
            focus::start(&next);
        }
        if next.clicked() {
            Some(Action::Import(std::mem::take(text)))
        } else if ui
            .add(Button::new("Open a file").icon(Icon::Folder))
            .clicked()
        {
            Some(Action::PickImport)
        } else {
            None
        }
    })
}

fn share_dialog(ui: &mut Ui, heading: &str, text: &str, missing: &[ModId], height: f32) -> Next {
    title(ui, heading);
    muted(
        ui,
        "Whoever imports this text gets the same mods in the same versions. Settings and saves are \
         not included.",
    );
    let list = ScrollArea::vertical().max_height((height - 60.0).max(120.0));
    focus::scroll(ui, list, |ui| {
        let mut text = text;
        ui.add(
            TextEdit::multiline(&mut text)
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY)
                .desired_rows(9)
                .margin(Margin::same(10)),
        );
    });
    if !missing.is_empty() {
        let names: Vec<_> = missing.iter().map(ModId::as_str).collect();
        let names = names.join(", ");
        let text = format!("Not included, because they come from this computer: {names}");
        ui.colored_label(theme::ACCENT, text);
    }
    buttons(ui, "Close", |ui| {
        let copy = ui.add(Button::new("Copy").icon(Icon::Copy).primary());
        focus::start(&copy);
        if copy.clicked() {
            Some(Action::CopyText(text.to_owned()))
        } else if ui.add(Button::new("Save as a file")).clicked() {
            Some(Action::SaveText(text.to_owned()))
        } else {
            None
        }
    })
}

fn problems_dialog(ui: &mut Ui, heading: &str, problems: &[Diagnostic], height: f32) -> Next {
    title(ui, heading);
    let list = ScrollArea::vertical().max_height(height);
    focus::scroll(ui, list, |ui| {
        for problem in problems {
            problem_card(ui, problem, |_| {});
        }
    });
    buttons(ui, "Close", |_| None::<Next>)
}
