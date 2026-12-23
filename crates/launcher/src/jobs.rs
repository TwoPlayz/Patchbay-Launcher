//! Work outside the thread that draws.
//!
//! Every job is a thread. When it is done it sends back a function that puts the result into the
//! [`App`], which runs on the drawing thread with the next frame.

use crate::app::App;
use eframe::egui::Context;
use patchbay_core::{Progress, Task};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Update = Box<dyn FnOnce(&mut App) + Send>;

pub struct Jobs {
    context: Context,
    sender: Sender<Update>,
    receiver: Receiver<Update>,
    running: Vec<Arc<Job>>,
}

/// What the player sees of a job.
pub struct Job {
    /// Jobs with a title block the window and can be cancelled there.
    pub title: Option<String>,
    /// Then the title only counts once the player has to wait for it.
    is_hidden: AtomicBool,
    cancel: AtomicBool,
    state: Mutex<State>,
}

#[derive(Debug, Clone, Default)]
pub struct State {
    pub what: String,
    pub done: u64,
    pub total: Option<u64>,
}

impl Job {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn reveal(&self) {
        self.is_hidden.store(false, Ordering::Relaxed);
    }

    fn is_shown(&self) -> bool {
        self.title.is_some() && !self.is_hidden.load(Ordering::Relaxed)
    }

    pub fn state(&self) -> State {
        self.state
            .lock()
            .map(|state| state.clone())
            .unwrap_or_default()
    }
}

impl Jobs {
    pub fn new(context: Context) -> Self {
        let (sender, receiver) = channel();
        Self {
            context,
            sender,
            receiver,
            running: Vec::new(),
        }
    }

    pub fn start<T: Send + 'static>(
        &mut self,
        title: Option<String>,
        work: impl FnOnce(Task) -> T + Send + 'static,
        done: impl FnOnce(&mut App, T) + Send + 'static,
    ) {
        let is_hidden = title.is_none();
        self.launch(title, is_hidden, work, done);
    }

    /// Nobody has to wait for it, unless somebody wants to do what is not possible meanwhile. Then
    /// it is [revealed](Job::reveal).
    pub fn start_quietly<T: Send + 'static>(
        &mut self,
        title: &str,
        work: impl FnOnce(Task) -> T + Send + 'static,
        done: impl FnOnce(&mut App, T) + Send + 'static,
    ) -> Arc<Job> {
        self.launch(Some(title.to_owned()), true, work, done)
    }

    fn launch<T: Send + 'static>(
        &mut self,
        title: Option<String>,
        is_hidden: bool,
        work: impl FnOnce(Task) -> T + Send + 'static,
        done: impl FnOnce(&mut App, T) + Send + 'static,
    ) -> Arc<Job> {
        let job = Arc::new(Job {
            title,
            is_hidden: AtomicBool::new(is_hidden),
            cancel: AtomicBool::new(false),
            state: Mutex::new(State::default()),
        });
        let started = job.clone();
        self.running.push(job.clone());
        let (context, sender) = (self.context.clone(), self.sender.clone());
        std::thread::spawn(move || {
            let show = |progress: Progress| {
                if let Ok(mut state) = job.state.lock() {
                    let Progress { what, done, total } = progress;
                    *state = State {
                        what: what.to_owned(),
                        done,
                        total,
                    };
                }
                context.request_repaint_after(Duration::from_millis(50));
            };
            let result = catch_unwind(AssertUnwindSafe(|| work(Task::new(&show, &job.cancel))));
            let update: Update = Box::new(move |app| {
                app.jobs.running.retain(|other| !Arc::ptr_eq(other, &job));
                match result {
                    Ok(result) => done(app, result),
                    Err(_) => app.notify_bug(),
                }
            });
            // It only fails if the window was closed, and then nobody waits for the result.
            let _ = sender.send(update);
            context.request_repaint();
        });
        started
    }

    /// The next result, to be applied to the app.
    pub fn next_update(&self) -> Option<Update> {
        self.receiver.try_recv().ok()
    }

    /// The job the player waits for.
    pub fn shown(&self) -> Option<Arc<Job>> {
        self.running.iter().find(|job| job.is_shown()).cloned()
    }

    pub fn is_idle(&self) -> bool {
        self.running.is_empty()
    }
}
