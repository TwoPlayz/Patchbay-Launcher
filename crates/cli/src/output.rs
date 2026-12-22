//! Talking to whoever typed the command.

use patchbay_core::diagnostic::{Diagnostic, Format, render, summary};
use patchbay_core::{Progress, Task};
use std::io::{IsTerminal, Write};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;

/// Why a command ended early.
pub enum Failure {
    Problems(Vec<Diagnostic>),
    /// Something that has nothing to do with a mod or the game and therefore no code.
    Message(String),
    /// The command was typed wrongly.
    Usage(String),
    /// Everything has been said already.
    Reported,
}

pub type Outcome<T = ()> = Result<T, Failure>;

impl From<Diagnostic> for Failure {
    fn from(problem: Diagnostic) -> Self {
        Self::Problems(vec![problem])
    }
}

impl From<Vec<Diagnostic>> for Failure {
    fn from(problems: Vec<Diagnostic>) -> Self {
        Self::Problems(problems)
    }
}

pub fn exit_code(outcome: Outcome) -> ExitCode {
    let Err(failure) = outcome else {
        return ExitCode::SUCCESS;
    };
    match failure {
        Failure::Problems(problems) => show_problems(&problems),
        Failure::Message(message) => eprintln!("error: {message}"),
        Failure::Usage(message) => {
            eprintln!("error: {message}\n\nFor more information, try '--help'.");
            return ExitCode::from(2);
        }
        Failure::Reported => {}
    }
    ExitCode::FAILURE
}

/// On the error output, where they do not get into the way of results.
pub fn show_problems(problems: &[Diagnostic]) {
    let format = Format::Human {
        color: can_color(&std::io::stderr()),
    };
    eprint!("{}", render(problems, format));
}

/// For commands whose result is a list of problems. Fails if one of them is an error.
pub fn report(problems: &[Diagnostic], format: Format) -> Outcome {
    let format = match format {
        Format::Human { .. } => Format::Human {
            color: can_color(&std::io::stdout()),
        },
        other => other,
    };
    print!("{}", render(problems, format));
    if let (Format::Human { .. }, Some(summary)) = (format, summary(problems)) {
        println!("{summary}");
    }
    if problems.iter().any(Diagnostic::is_error) {
        Err(Failure::Reported)
    } else {
        Ok(())
    }
}

fn can_color(output: &impl IsTerminal) -> bool {
    output.is_terminal() && std::env::var_os("NO_COLOR").is_none() && understands_colors()
}

/// The old console window shows colour codes as text unless asked not to.
#[cfg(windows)]
fn understands_colors() -> bool {
    use windows_sys::Win32::System::Console::{
        ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, GetStdHandle, STD_ERROR_HANDLE,
        STD_OUTPUT_HANDLE, SetConsoleMode,
    };
    let enable = |which| {
        let mut mode = 0;
        // SAFETY: plain calls; an invalid handle only makes them fail.
        unsafe {
            let handle = GetStdHandle(which);
            GetConsoleMode(handle, &mut mode) != 0
                && SetConsoleMode(handle, mode | ENABLE_VIRTUAL_TERMINAL_PROCESSING) != 0
        }
    };
    enable(STD_OUTPUT_HANDLE) | enable(STD_ERROR_HANDLE)
}

#[cfg(not(windows))]
fn understands_colors() -> bool {
    true
}

/// Runs something that takes a while and shows how far it is. If nobody is watching, only downloads
/// are named: the log of a workflow has to tell whose server it is waiting for.
pub fn with_progress<T>(work: impl FnOnce(Task) -> T) -> T {
    static NEVER: AtomicBool = AtomicBool::new(false);
    // Names of mods are texts of strangers and must not control the terminal.
    let plain =
        |text: &str| -> String { text.chars().filter(|c| !c.is_control()).take(60).collect() };
    let shown = Mutex::new(String::new());
    if !std::io::stderr().is_terminal() {
        let progress = |step: Progress<'_>| {
            let mut shown = shown
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if step.what.starts_with("Downloading") && *shown != step.what {
                eprintln!("{} ...", plain(step.what));
                *shown = step.what.to_owned();
            }
        };
        return work(Task::new(&progress, &NEVER));
    }
    let show = |text: String| {
        let mut shown = shown
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if *shown != text {
            let blank = " ".repeat(shown.chars().count().saturating_sub(text.chars().count()));
            eprint!("\r{text}{blank}\r");
            let _ = std::io::stderr().flush();
            *shown = text;
        }
    };
    let progress = |step: Progress<'_>| {
        let what = plain(step.what);
        show(match step.total.filter(|total| *total > 0) {
            Some(total) => format!("{what} {} %", step.done.min(total) * 100 / total),
            None => format!("{what} ..."),
        });
    };
    let result = work(Task::new(&progress, &NEVER));
    show(String::new());
    result
}

/// A path as it can be typed again.
pub fn typed(path: &Path) -> String {
    let path = path.display().to_string();
    let is_plain = |c: char| c.is_alphanumeric() || r"\/:._-".contains(c);
    if path.chars().all(is_plain) {
        path
    } else {
        format!("\"{path}\"")
    }
}

/// Asks for a decision. No answer means no.
pub fn confirm(question: &str) -> Outcome {
    print!("{question} [y/N] ");
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    let _ = std::io::stdin().read_line(&mut answer);
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        return Ok(());
    }
    if answer.is_empty() {
        println!();
    }
    Err(Failure::Message(
        "nothing was changed. Use --yes to agree without being asked".to_owned(),
    ))
}
