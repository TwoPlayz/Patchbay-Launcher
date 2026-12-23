//! What reaches beyond Patchbay's own folder: Steam, the running game and the network. The demo
//! mode puts something harmless in its place.

use crate::link::scheme;
use crate::updates::Updater;
use patchbay_core::Home;
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::instance::Instances;
use patchbay_core::launch::{Phase, Prepared, Session, Status};
use patchbay_core::registry::{self, Source};
use patchbay_core::steam::{self, Game, Steam};
use std::process::Command;
use std::sync::Arc;

pub trait Platform: Send + Sync {
    fn steam(&self) -> Result<Steam, Diagnostic>;

    fn start(
        &self,
        prepared: &Prepared,
        steam: &Steam,
        game: &Game,
        home: &Home,
    ) -> Result<Box<dyn Follow>, Diagnostic>;

    /// Starts the game as Steam would, without Patchbay.
    fn start_without_mods(&self, steam: &Steam) -> Result<(), Diagnostic>;

    fn is_running(&self) -> bool;

    /// The instance the game runs with and how to follow it, if Patchbay was closed and opened again
    /// meanwhile.
    fn find_running(&self, _home: &Home) -> Option<(String, Box<dyn Follow>)> {
        None
    }

    /// Closes the game and returns when it is gone.
    fn stop(&self) -> Result<(), Diagnostic>;

    fn open_registry(&self, location: &str) -> Result<Box<dyn Source>, Diagnostic>;

    /// Whether this is a real desktop: links and folders are opened, and controllers are read.
    /// Tests must do neither.
    fn opens_windows(&self) -> bool {
        true
    }

    /// Makes `patchbay://` links open this program, or no program any more.
    fn open_links(&self, _is_on: bool) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Asks the player in a window of its own, in front of the game. Without anybody to ask, the
    /// answer is no.
    fn ask(&self, _question: &str) -> bool {
        false
    }

    /// Opens a page in the browser.
    fn open_page(&self, _address: &str) -> Result<(), Diagnostic> {
        Ok(())
    }

    /// Where newer versions of Patchbay come from. Asked once, when the program starts.
    fn updates(&self) -> Option<Arc<dyn Updater>> {
        None
    }
}

/// One start of the game, watched from outside.
pub trait Follow: Send {
    fn poll(&mut self) -> Seen;
}

/// What can be seen of it.
#[derive(Debug, Clone, PartialEq)]
pub struct Seen {
    pub phase: Phase,
    pub status: Option<Status>,
    /// Why no mod was loaded, if anybody could say it.
    pub reason: Option<String>,
}

impl Seen {
    pub fn new(phase: Phase, status: Option<Status>) -> Self {
        Self {
            phase,
            status,
            reason: None,
        }
    }

    pub fn is_over(&self) -> bool {
        matches!(self.phase, Phase::Closed | Phase::Crashed)
    }

    /// What is left to say if the player ended the game. That it did not end by itself is nobody's
    /// mistake, and neither is it that no mod was loaded yet.
    pub fn after_stop(self) -> Option<Self> {
        let is_silent = self.status.is_none() && self.reason.is_none();
        match self.phase {
            Phase::Closed | Phase::Crashed if is_silent => None,
            Phase::Crashed => Some(Self {
                phase: Phase::Closed,
                ..self
            }),
            _ => Some(self),
        }
    }
}

impl From<&Session> for Seen {
    fn from(session: &Session) -> Self {
        let reason = session.reason().map(str::to_owned);
        Self {
            reason,
            ..Self::new(session.phase(), session.status().cloned())
        }
    }
}

impl Follow for Session {
    fn poll(&mut self) -> Seen {
        // The log viewer reads the log itself, because it also shows logs of earlier starts.
        let _ = Session::poll(self);
        Seen::from(&*self)
    }
}

/// The real thing.
pub struct Desktop;

impl Platform for Desktop {
    fn steam(&self) -> Result<Steam, Diagnostic> {
        Steam::find()
    }

    fn start(
        &self,
        prepared: &Prepared,
        steam: &Steam,
        game: &Game,
        home: &Home,
    ) -> Result<Box<dyn Follow>, Diagnostic> {
        Ok(Box::new(prepared.start(steam, game, home)?))
    }

    fn start_without_mods(&self, steam: &Steam) -> Result<(), Diagnostic> {
        let mut command = Command::new(steam.exe());
        command.args(["-applaunch", &steam::APP_ID.to_string()]);
        command.spawn().map(drop).map_err(|error| {
            let program = steam.exe();
            Diagnostic::new(
                &codes::LAUNCH_FAILED,
                format!("cannot start {}: {error}", program.display()),
            )
        })
    }

    fn is_running(&self) -> bool {
        steam::is_running()
    }

    fn find_running(&self, home: &Home) -> Option<(String, Box<dyn Follow>)> {
        let names = Instances::new(home).list().unwrap_or_default();
        names.into_iter().find_map(|name| {
            let session = Session::running(home, &name)?;
            Some((name, Box::new(session) as Box<dyn Follow>))
        })
    }

    fn stop(&self) -> Result<(), Diagnostic> {
        steam::stop()
    }

    fn open_registry(&self, location: &str) -> Result<Box<dyn Source>, Diagnostic> {
        registry::open_source(location)
    }

    fn open_links(&self, is_on: bool) -> Result<(), Diagnostic> {
        if !is_on {
            return scheme::unregister();
        }
        let program = std::env::current_exe().map_err(|error| {
            let problem = format!("Windows does not say where Patchbay is: {error}");
            Diagnostic::new(&codes::FILE_ACCESS, problem)
        })?;
        // The program may have been moved since the last time.
        if scheme::is_registered(&program) {
            return Ok(());
        }
        scheme::register(&program)
    }

    #[cfg(windows)]
    fn ask(&self, question: &str) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IDYES, MB_DEFBUTTON2, MB_ICONQUESTION, MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
            MessageBoxW,
        };
        let (text, title) = (wide(question), wide("Patchbay"));
        // Whoever still plays with the keyboard says no with it, not yes.
        let kind = MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_TOPMOST | MB_SETFOREGROUND;
        // SAFETY: both texts end with a zero and live until the window is closed.
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), kind) == IDYES }
    }

    #[cfg(windows)]
    fn updates(&self) -> Option<Arc<dyn Updater>> {
        crate::updates::updater()
    }

    #[cfg(windows)]
    fn open_page(&self, address: &str) -> Result<(), Diagnostic> {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let failed = |why: &str| {
            Diagnostic::new(
                &codes::LAUNCH_FAILED,
                format!("cannot open {address}: {why}"),
            )
        };
        // Windows would also start a program this way.
        if !patchbay_core::manifest::is_https_address(address) {
            return Err(failed("it is no page"));
        }
        let (verb, file) = (wide("open"), wide(address));
        let none = std::ptr::null();
        // SAFETY: both texts end with a zero and live until the call returns.
        let result = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                none,
                none,
                SW_SHOWNORMAL,
            )
        };
        // The number is an old kind of handle. Everything above 32 means that it worked.
        if result as usize > 32 {
            Ok(())
        } else {
            Err(failed("Windows found no browser"))
        }
    }
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}
