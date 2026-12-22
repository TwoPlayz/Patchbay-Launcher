//! Progress and cancellation for work that takes a while.

use crate::diagnostic::{Diagnostic, codes};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress<'a> {
    /// What is happening, ready to be shown: "Downloading Fancy Highway 1.2.0".
    pub what: &'a str,
    /// Bytes, or steps if the work has no size.
    pub done: u64,
    pub total: Option<u64>,
}

/// Handed to every long operation. The caller keeps the flag and may set it from another thread;
/// the operation then ends soon with [`codes::CANCELLED`] and leaves nothing half done.
#[derive(Clone, Copy)]
pub struct Task<'a> {
    progress: &'a (dyn Fn(Progress<'_>) + Sync),
    cancel: &'a AtomicBool,
}

impl<'a> Task<'a> {
    pub fn new(progress: &'a (dyn Fn(Progress<'_>) + Sync), cancel: &'a AtomicBool) -> Self {
        Self { progress, cancel }
    }

    /// Reports to nobody and cannot be cancelled.
    pub fn quiet() -> Task<'static> {
        static NEVER: AtomicBool = AtomicBool::new(false);
        Task {
            progress: &|_| {},
            cancel: &NEVER,
        }
    }

    /// Reports how far the work is, and fails if it should stop.
    pub fn step(&self, what: &str, done: u64, total: Option<u64>) -> Result<(), Diagnostic> {
        self.check()?;
        (self.progress)(Progress { what, done, total });
        Ok(())
    }

    pub fn check(&self) -> Result<(), Diagnostic> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Diagnostic::new(&codes::CANCELLED, "cancelled"))
        } else {
            Ok(())
        }
    }
}
