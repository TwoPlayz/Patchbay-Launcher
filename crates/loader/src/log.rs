//! The session log. The loader, the .NET runtime half and every mod write to this one file.
//!
//! One line per message: `12:34:56.789 warn  [source] text`. Continuation lines are indented, so
//! the launcher can group a stack trace with the message it belongs to.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

impl Level {
    /// Levels cross the .NET boundary as numbers; anything unknown counts as the most severe.
    pub fn from_number(number: u32) -> Self {
        match number {
            0 => Self::Debug,
            1 => Self::Info,
            2 => Self::Warn,
            _ => Self::Error,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Debug => "debug",
            Self::Info => "info ",
            Self::Warn => "warn ",
            Self::Error => "error",
        }
    }
}

static FILE: Mutex<Option<File>> = Mutex::new(None);

pub fn open(path: &Path) {
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    *FILE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = File::create(path).ok();
}

pub fn write(level: Level, source: &str, text: &str) {
    let mut time = unsafe { core::mem::zeroed() };
    unsafe { GetLocalTime(&mut time) };
    let mut line = format!(
        "{:02}:{:02}:{:02}.{:03} {} [{source}] ",
        time.wHour,
        time.wMinute,
        time.wSecond,
        time.wMilliseconds,
        level.name()
    );
    for (index, part) in text.trim_end().lines().enumerate() {
        if index > 0 {
            line.push_str("\n    ");
        }
        line.push_str(part);
    }
    line.push('\n');
    if let Some(file) = &mut *FILE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) {
        // One write per message and no buffer: the last line must survive a crash.
        let _ = file.write_all(line.as_bytes());
    }
}

pub fn info(text: &str) {
    write(Level::Info, "loader", text);
}

pub fn error(text: &str) {
    write(Level::Error, "loader", text);
}

/// Sends Rust panics to the log instead of a console nobody sees.
pub fn catch_panics() {
    std::panic::set_hook(Box::new(|panic| error(&format!("internal error: {panic}"))));
}
