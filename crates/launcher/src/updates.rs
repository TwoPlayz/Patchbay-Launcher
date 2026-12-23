//! Newer versions of Patchbay itself: when to look for one and when to ask the player.
//! `patchbay_core::update` does the work.

use crate::app::{Action, App};
use crate::dialogs::Dialog;
use crate::markdown::Document;
use crate::theme;
use crate::widgets::{Button, framed, muted, section};
use eframe::egui::{Align, Context, Layout, Popup, Ui, ViewportCommand};
use patchbay_core::Task;
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::update::Release;
use std::sync::Arc;
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(4 * 60 * 60);
/// Nobody answered. The connection may be back soon.
const AFTER_FAILURE: Duration = Duration::from_secs(15 * 60);
/// How long the player has to do nothing before a question appears by itself. Else the next click
/// would answer it.
const QUIET: Duration = Duration::from_secs(1);

/// Finds a newer Patchbay and puts it in the place of this one.
pub trait Updater: Send + Sync {
    fn find(&self, task: Task) -> Result<Option<Release>, Diagnostic>;

    /// After this the window of the new program is open, and this program has to end. After an error
    /// everything is as before.
    fn replace(&self, release: &Release, task: Task) -> Result<(), Diagnostic>;

    /// Called once, from a thread, when the window of this program is open.
    fn opened(&self);
}

/// A newer version, ready to be shown.
#[derive(Debug, Clone)]
pub struct Offer {
    pub release: Release,
    pub notes: Document,
}

enum News {
    /// Nobody has answered yet.
    Unknown,
    None,
    Newer(Offer),
}

pub struct State {
    updater: Option<Arc<dyn Updater>>,
    news: News,
    next_look: Instant,
    /// Once is enough until Patchbay is opened again. The newer version stays on the page About.
    was_asked: bool,
    last_input: Instant,
    frames: u8,
}

impl State {
    pub fn new(updater: Option<Arc<dyn Updater>>) -> Self {
        Self {
            updater,
            news: News::Unknown,
            next_look: Instant::now(),
            was_asked: false,
            last_input: Instant::now(),
            frames: 0,
        }
    }

    pub fn look_now(&mut self) {
        self.next_look = Instant::now();
    }

    /// The player does something.
    pub fn touch(&mut self) {
        self.last_input = Instant::now();
    }
}

impl App {
    /// To be called after every frame.
    pub(crate) fn follow_updates(&mut self, context: &Context) {
        let Some(updater) = self.updates.updater.clone() else {
            return;
        };
        match self.updates.frames {
            0 => context.request_repaint(),
            // The one before is on the screen now.
            1 => {
                let updater = updater.clone();
                std::thread::spawn(move || updater.opened());
            }
            _ => {}
        }
        self.updates.frames = self.updates.frames.saturating_add(1);

        let is_touched =
            context.input(|input| !input.raw.events.is_empty() || input.pointer.any_down());
        if is_touched {
            self.updates.touch();
        }
        if Instant::now() >= self.updates.next_look {
            self.look_for_update(updater);
        }
        let wait = self.updates.next_look - Instant::now();
        context.request_repaint_after(wait);
        self.offer_update(context);
    }

    fn look_for_update(&mut self, updater: Arc<dyn Updater>) {
        self.updates.next_look = Instant::now() + EVERY;
        let look = move |task: Task| {
            let found = updater.find(task)?;
            Ok(found.map(|release| Offer {
                notes: Document::parse(&release.notes),
                release,
            }))
        };
        self.jobs
            .start(None, look, |app, found: Result<_, Diagnostic>| {
                match found {
                    Ok(Some(offer)) => app.updates.news = News::Newer(offer),
                    Ok(None) => app.updates.news = News::None,
                    // Nobody has asked for this, so nobody has to know.
                    Err(_) => app.updates.next_look = Instant::now() + AFTER_FAILURE,
                }
            });
    }

    /// Asks as soon as the player is not in the middle of something.
    fn offer_update(&mut self, context: &Context) {
        let News::Newer(offer) = &self.updates.news else {
            return;
        };
        if self.updates.was_asked || self.is_in_something(context) {
            return;
        }
        let quiet = self.updates.last_input.elapsed();
        if quiet < QUIET {
            context.request_repaint_after(QUIET - quiet);
            return;
        }
        self.dialog = Some(Dialog::Update {
            offer: offer.clone(),
            by_itself: true,
        });
        self.updates.was_asked = true;
        context.request_repaint();
    }

    fn is_in_something(&self, context: &Context) -> bool {
        let is_asked = self.welcome.is_some() || self.dialog.is_some();
        let is_typing = self.was_typing || self.typing.is_some();
        // The game would be in the way of the question, and the question in the way of the game.
        let is_playing = self.is_busy() || self.is_stopping || self.plays_soon;
        is_asked || is_typing || is_playing || !self.is_idle() || Popup::is_any_open(context)
    }

    pub(crate) fn update_patchbay(&mut self, context: &Context, release: Release) {
        let Some(updater) = self.updates.updater.clone() else {
            return;
        };
        let (context, page) = (context.clone(), release.page());
        self.jobs.start(
            Some("Updating Patchbay".into()),
            move |task: Task| updater.replace(&release, task),
            move |app, result| match result {
                Ok(()) => context.send_viewport_cmd(ViewportCommand::Close),
                Err(problem) if problem.code == &codes::CANCELLED => {}
                Err(problem) => app.dialog = Some(Dialog::UpdateFailed { problem, page }),
            },
        );
    }

    pub(crate) fn open_page(&mut self, address: &str) {
        if let Err(problem) = self.backend.platform.open_page(address) {
            self.show_problems("This did not work", vec![problem]);
        }
    }

    /// For the page About.
    pub(crate) fn update_line(&mut self, ui: &mut Ui) {
        let offer = match &self.updates.news {
            News::Unknown => return,
            News::None => {
                muted(ui, "This is the newest version.");
                return;
            }
            News::Newer(offer) => offer,
        };
        let edge = theme::stroke(1.0, theme::ACCENT);
        let is_clicked = framed(ui, theme::PANEL, edge, |ui| {
            ui.horizontal(|ui| {
                section(
                    ui,
                    &format!("Patchbay {} is available", offer.release.version),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(Button::new("See what is new").primary()).clicked()
                })
                .inner
            })
            .inner
        });
        if is_clicked {
            self.actions.push(Action::Ask(Dialog::Update {
                offer: offer.clone(),
                by_itself: false,
            }));
            self.updates.was_asked = true;
        }
    }
}

#[cfg(windows)]
pub use real::updater;

#[cfg(windows)]
mod real {
    use super::Updater;
    use crate::backend::VERSION;
    use patchbay_core::diagnostic::Diagnostic;
    use patchbay_core::registry::HttpSource;
    use patchbay_core::update::{self, Program, Release};
    use patchbay_core::{Task, Version};
    use std::sync::Arc;

    struct GitHub {
        source: HttpSource,
        program: Program,
        version: Version,
    }

    /// Nothing for a program that somebody has built to try it out. It would replace itself. Only a
    /// release is built with the address of the registry.
    pub fn updater() -> Option<Arc<dyn Updater>> {
        option_env!("PATCHBAY_REGISTRY")?;
        Some(Arc::new(GitHub {
            source: update::github().ok()?,
            program: Program::running()?,
            version: VERSION.parse().ok()?,
        }))
    }

    impl Updater for GitHub {
        fn find(&self, task: Task) -> Result<Option<Release>, Diagnostic> {
            let found = update::find(&self.source, &self.version, task)?;
            Ok(found.filter(|release| !self.program.is(release, task)))
        }

        fn replace(&self, release: &Release, task: Task) -> Result<(), Diagnostic> {
            self.program.replace(release, &self.source, task)
        }

        fn opened(&self) {
            update::say_ready();
            self.program.tidy();
        }
    }
}
