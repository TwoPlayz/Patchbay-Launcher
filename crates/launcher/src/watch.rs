//! Follows the log and the running game from a thread of its own.

use crate::platform::{Follow, Seen};
use eframe::egui::Context;
use patchbay_core::launch::{LogEntry, LogReader};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

const PAUSE: Duration = Duration::from_millis(600);

enum Order {
    /// Read these logs from their start.
    Logs {
        paths: Vec<PathBuf>,
        number: u64,
    },
    Session(Option<Box<dyn Follow>>),
}

pub struct Report {
    /// Which call of [`Watch::logs`] the entries belong to.
    pub log: u64,
    pub entries: Vec<LogEntry>,
    pub session: Option<Seen>,
    /// Whether the game runs, however it was started.
    pub is_running: bool,
}

/// The thread ends when this is dropped.
pub struct Watch {
    orders: Sender<Order>,
    reports: Receiver<Report>,
    log: u64,
}

impl Watch {
    pub fn start(context: Context, is_running: impl Fn() -> bool + Send + 'static) -> Self {
        let (orders, inbox) = channel();
        let (outbox, reports) = channel();
        std::thread::spawn(move || follow(&context, &inbox, &outbox, &is_running));
        Self {
            orders,
            reports,
            log: 0,
        }
    }

    /// Reads logs from their start. Reports about the previous ones can still arrive; they carry
    /// another number.
    pub fn logs(&mut self, paths: Vec<PathBuf>) {
        self.log += 1;
        let _ = self.orders.send(Order::Logs {
            paths,
            number: self.log,
        });
    }

    /// Follows this start of the game instead of the last one.
    pub fn session(&mut self, session: Option<Box<dyn Follow>>) {
        let _ = self.orders.send(Order::Session(session));
    }

    pub fn next_report(&self) -> Option<Report> {
        let mut report = self.reports.try_recv().ok()?;
        if report.log != self.log {
            report.entries.clear();
        }
        Some(report)
    }
}

fn follow(
    context: &Context,
    orders: &Receiver<Order>,
    reports: &Sender<Report>,
    is_running: &dyn Fn() -> bool,
) {
    let mut logs: Vec<LogReader> = Vec::new();
    let mut number = 0;
    let mut session: Option<Box<dyn Follow>> = None;
    let mut last = None;
    loop {
        match orders.recv_timeout(PAUSE) {
            Ok(Order::Logs { paths, number: new }) => {
                (logs, number) = (paths.into_iter().map(LogReader::new).collect(), new);
            }
            Ok(Order::Session(new)) => session = new,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let entries: Vec<_> = logs.iter_mut().flat_map(LogReader::read).collect();
        let state = session.as_mut().map(|session| session.poll());
        if state.as_ref().is_some_and(Seen::is_over) {
            session = None;
        }
        let now = (state.clone(), is_running());
        let is_new = last.as_ref() != Some(&now);
        if is_new || !entries.is_empty() {
            let report = Report {
                log: number,
                entries,
                session: state,
                is_running: now.1,
            };
            if reports.send(report).is_err() {
                return;
            }
            context.request_repaint();
            last = Some(now);
        }
    }
}
