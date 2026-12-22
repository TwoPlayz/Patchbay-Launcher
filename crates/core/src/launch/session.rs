//! Watching a running game through its session file and its log.

use crate::home::Home;
use crate::steam;
use serde::Deserialize;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A game that runs this long without a session file runs without mods. Checking all files and
/// starting .NET takes a few seconds, on a slow disk longer.
const SILENCE: Duration = Duration::from_secs(30);
/// How the last line of `version.dll` ends if it could not start the loader.
const REFUSAL: &str = "; the game runs without mods";

/// The session file, written by `Patchbay.Runtime`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Status {
    pub process: u32,
    state: RuntimeState,
    /// In load order.
    pub mods: Vec<ModStatus>,
    /// The first errors of the session. All of them are in the log.
    pub errors: Vec<SessionError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RuntimeState {
    Starting,
    Running,
    Failed,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ModStatus {
    pub id: String,
    pub name: String,
    pub version: String,
    pub state: ModState,
    /// Why it failed.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModState {
    Waiting,
    Loaded,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SessionError {
    /// Id of a mod, or `runtime`.
    pub source: String,
    pub text: String,
    /// In UTC, such as `2026-01-31T12:00:00.1234567Z`.
    pub time: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Steam has not started the game yet, or the game has not come far enough to say anything.
    Waiting,
    /// The runtime started, the mods wait for the first frame.
    Starting,
    Running,
    /// The game runs, but without mods. [`Session::reason`] says why, if anybody could tell.
    Failed,
    /// The game was closed normally, or ended after it had run without mods.
    Closed,
    /// The game is gone without having been closed.
    Crashed,
}

/// One start of the game. Call [`Session::poll`] now and then, about once per second.
#[derive(Debug)]
pub struct Session {
    path: PathBuf,
    log: LogReader,
    bootstrap_log: PathBuf,
    status: Option<Status>,
    phase: Phase,
    /// When the game was seen running first and last, even if the runtime never wrote anything.
    seen: Option<(Instant, Instant)>,
    reason: Option<String>,
}

impl Session {
    pub(super) fn new(path: PathBuf, log: &Path, bootstrap_log: PathBuf) -> Self {
        Self {
            path,
            log: LogReader::new(log),
            bootstrap_log,
            status: None,
            phase: Phase::Waiting,
            seen: None,
            reason: None,
        }
    }

    /// The last start with an instance, if it was one without mods. Its files stay until the next.
    pub fn last_without_mods(home: &Home, instance: &str) -> Option<Self> {
        if !home.launch_file(instance).exists() {
            // A log can be older than the instance: it stays when an instance is deleted.
            return None;
        }
        let bootstrap_log = bootstrap_log_of(home, instance).unwrap_or_default();
        let mut session = Self::new(home.session(instance), &home.log(instance), bootstrap_log);
        // The log holds its newest message back until it rests.
        for _ in 0..2 {
            session.poll_with(|_| false, || false, Instant::now());
        }
        (session.phase == Phase::Failed).then_some(Self {
            phase: Phase::Closed,
            ..session
        })
    }

    /// The start with this instance that still goes on, whoever began it.
    pub fn running(home: &Home, instance: &str) -> Option<Self> {
        Self::running_with(home, instance, steam::is_game_process, steam::is_running)
    }

    fn running_with(
        home: &Home,
        instance: &str,
        is_alive: impl Fn(u32) -> bool,
        is_running: impl Fn() -> bool,
    ) -> Option<Self> {
        let path = home.session(instance);
        let bootstrap_log = bootstrap_log_of(home, instance);
        let goes_on = match read_status(&path) {
            Some(status) => is_alive(status.process),
            // The runtime has not come far enough. Then it is the instance that was started last.
            None => bootstrap_log.is_some() && is_running(),
        };
        let bootstrap_log = bootstrap_log.unwrap_or_default();
        goes_on.then(|| Self::new(path, &home.log(instance), bootstrap_log))
    }

    /// Looks what happened and returns the new lines of the log.
    pub fn poll(&mut self) -> Vec<LogEntry> {
        self.poll_with(steam::is_game_process, steam::is_running, Instant::now())
    }

    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// What the runtime reported last.
    pub fn status(&self) -> Option<&Status> {
        self.status.as_ref()
    }

    /// Why no mod was loaded, if the runtime, the loader or `version.dll` could say it.
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }

    fn poll_with(
        &mut self,
        is_alive: impl Fn(u32) -> bool,
        is_running: impl Fn() -> bool,
        now: Instant,
    ) -> Vec<LogEntry> {
        // First the process, then the file: the runtime writes the file before it ends.
        let was_alive = match &self.status {
            Some(status) => is_alive(status.process),
            None => is_running(),
        };
        if was_alive {
            self.seen = Some((self.seen.map_or(now, |(first, _)| first), now));
        }
        // While the file is being replaced it cannot be read. The last status is good enough then.
        if let Some(status) = read_status(&self.path) {
            self.status = Some(status);
        }
        let entries = self.log.read();
        let state = self.status.as_ref().map(|status| status.state);
        self.reason = match &self.status {
            None => {
                let error = entries.iter().rfind(|entry| entry.level == Level::Error);
                let found = error.map(|entry| entry.text.clone());
                found
                    .or(self.reason.take())
                    .or_else(|| read_refusal(&self.bootstrap_log))
            }
            Some(status) if status.state == RuntimeState::Failed => {
                let error = status
                    .errors
                    .iter()
                    .rfind(|error| error.source == "runtime");
                error.map(|error| error.text.clone())
            }
            Some(_) => None,
        };
        let is_silent = self
            .seen
            .is_some_and(|(first, last)| last - first >= SILENCE);
        let is_without_mods = match state {
            None => self.reason.is_some() || is_silent,
            Some(state) => state == RuntimeState::Failed,
        };
        let is_gone = self.seen.is_some() && !was_alive;
        self.phase = match state {
            Some(RuntimeState::Closed) => Phase::Closed,
            // Without mods nothing in the game can say how it ended, and no mod is to blame.
            _ if is_gone && is_without_mods => Phase::Closed,
            _ if is_gone => Phase::Crashed,
            _ if is_without_mods => Phase::Failed,
            Some(RuntimeState::Starting) => Phase::Starting,
            Some(_) => Phase::Running,
            None => Phase::Waiting,
        };
        entries
    }
}

fn read_status(path: &Path) -> Option<Status> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// The last thing `version.dll` wrote, if it was that the loader did not start.
fn read_refusal(bootstrap_log: &Path) -> Option<String> {
    let text = std::fs::read_to_string(bootstrap_log).ok()?;
    let (_, message) = text.lines().last()?.split_once("] ")?;
    message.strip_suffix(REFUSAL).map(str::to_owned)
}

/// The logs of the last start with an instance, in the order they were begun.
pub fn logs(home: &Home, instance: &str) -> Vec<PathBuf> {
    bootstrap_log_of(home, instance)
        .into_iter()
        .chain([home.log(instance)])
        .collect()
}

/// `version.dll` has one log for everything. It is about this instance if that was started last.
fn bootstrap_log_of(home: &Home, instance: &str) -> Option<PathBuf> {
    let written = |path: &Path| path.metadata().and_then(|data| data.modified()).ok();
    let own = home.launch_file(instance);
    let time = written(&own)?;
    let files = std::fs::read_dir(own.parent()?)
        .ok()?
        .flatten()
        .map(|entry| entry.path());
    let mut others = files.filter(|path| path.extension() == own.extension());
    others
        .all(|other| written(&other) <= Some(time))
        .then(|| home.bootstrap_log())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

/// One message with all its lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// Local time, such as `12:34:56.789`. Empty in the log of `version.dll`, which has none.
    pub time: String,
    pub level: Level,
    /// `bootstrap`, `loader`, `runtime` or the id of a mod.
    pub source: String,
    pub text: String,
}

/// Reads a log while it is being written.
#[derive(Debug)]
pub struct LogReader {
    path: PathBuf,
    position: u64,
    /// Read, but maybe not complete.
    pending: Vec<u8>,
}

impl LogReader {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            position: 0,
            pending: Vec::new(),
        }
    }

    /// New messages since the last call; none if there is no log yet. The newest message is held
    /// back until the log rests, because more lines may belong to it.
    pub fn read(&mut self) -> Vec<LogEntry> {
        let before = self.pending.len();
        // A problem while reading means that there is nothing new now.
        let _ = self.read_new();
        let is_resting = self.pending.len() == before;
        let end = self
            .pending
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |at| at + 1);
        let text = String::from_utf8_lossy(&self.pending[..end]).into_owned();

        let mut entries: Vec<LogEntry> = Vec::new();
        let (mut offset, mut last_start) = (0, 0);
        for line in text.lines() {
            if let Some(entry) = LogEntry::parse(line) {
                last_start = offset;
                entries.push(entry);
            } else if let Some(last) = entries.last_mut() {
                last.text.push('\n');
                last.text
                    .push_str(line.strip_prefix("    ").unwrap_or(line));
            }
            offset += line.len() + 1;
        }
        if is_resting {
            self.pending.drain(..end);
        } else if entries.pop().is_some() {
            self.pending.drain(..last_start);
        }
        entries
    }

    fn read_new(&mut self) -> std::io::Result<()> {
        let mut file = File::open(&self.path)?;
        if file.metadata()?.len() < self.position {
            // The game was started again and replaced the log.
            self.position = 0;
            self.pending.clear();
        }
        file.seek(SeekFrom::Start(self.position))?;
        self.position += file.read_to_end(&mut self.pending)? as u64;
        Ok(())
    }
}

impl LogEntry {
    /// `12:34:56.789 warn  [source] text`, or `[bootstrap 0.1.0] text`.
    fn parse(line: &str) -> Option<Self> {
        if let Some(rest) = line.strip_prefix("[bootstrap ") {
            let text = rest.split_once("] ")?.1.to_owned();
            let level = if text.ends_with(REFUSAL) {
                Level::Error
            } else {
                Level::Info
            };
            return Some(Self {
                time: String::new(),
                level,
                source: "bootstrap".to_owned(),
                text,
            });
        }
        let (time, rest) = line.split_at_checked(12)?;
        let is_time = time.bytes().zip(*b"00:00:00.000").all(|(byte, form)| {
            if form == b'0' {
                byte.is_ascii_digit()
            } else {
                byte == form
            }
        });
        let (level, rest) = rest.strip_prefix(' ')?.split_at_checked(5)?;
        let level = match level {
            "debug" => Level::Debug,
            "info " => Level::Info,
            "warn " => Level::Warn,
            "error" => Level::Error,
            _ => return None,
        };
        let (source, text) = rest.strip_prefix(" [")?.split_once(']')?;
        let text = text.strip_prefix(' ').unwrap_or(text);
        is_time.then(|| Self {
            time: time.to_owned(),
            level,
            source: source.to_owned(),
            text: text.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files;
    use std::io::Write;

    fn log_file() -> (tempfile::TempDir, PathBuf, LogReader) {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("x.log");
        let reader = LogReader::new(&path);
        (folder, path, reader)
    }

    fn append(path: &Path, text: &str) {
        let mut file = File::options()
            .append(true)
            .create(true)
            .open(path)
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn texts(entries: Vec<LogEntry>) -> Vec<String> {
        entries
            .into_iter()
            .map(|entry| format!("{}: {}", entry.source, entry.text))
            .collect()
    }

    #[test]
    fn messages_arrive_once_and_with_all_their_lines() {
        let (_folder, path, mut reader) = log_file();
        assert!(reader.read().is_empty(), "there is no file yet");
        append(
            &path,
            "12:34:56.789 info  [loader] ready\n12:34:57.001 error [a.b] broken\n",
        );
        assert_eq!(texts(reader.read()), ["loader: ready"]);
        append(
            &path,
            "    at X\n    [not a header]\n12:34:58.000 warn  [a.b] half a li",
        );
        assert_eq!(texts(reader.read()), Vec::<String>::new(), "it may go on");
        append(&path, "ne \u{e4}\n");
        assert_eq!(texts(reader.read()), ["a.b: broken\nat X\n[not a header]"]);
        assert_eq!(
            texts(reader.read()),
            ["a.b: half a line \u{e4}"],
            "the log rests"
        );
        assert!(reader.read().is_empty());
    }

    #[test]
    fn a_replaced_log_is_read_from_the_start() {
        let (_folder, path, mut reader) = log_file();
        append(
            &path,
            "12:34:56.789 info  [loader] a long message of the first start\n",
        );
        reader.read();
        assert_eq!(reader.read().len(), 1);
        std::fs::write(&path, "12:40:00.000 debug [x] new\n").unwrap();
        reader.read();
        let entries = reader.read();
        assert_eq!(
            (entries[0].level, entries[0].text.as_str()),
            (Level::Debug, "new")
        );
        assert_eq!(entries[0].time, "12:40:00.000");
    }

    #[test]
    fn only_real_headers_start_a_message() {
        assert!(LogEntry::parse("12:34:56.789 info  [a] x").is_some());
        for line in [
            "",
            "x",
            "12:34:56.789",
            "12-34:56.789 info  [a] x",
            "12:34:56.789 fatal [a] x",
            "\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4} info  [a] x",
        ] {
            assert!(LogEntry::parse(line).is_none(), "{line}");
        }
    }

    /// Exactly as `managed/Patchbay.Runtime/Session.cs` writes it.
    fn session_file(state: &str) -> String {
        format!(
            r#"{{
  "format": 1,
  "instance": "main",
  "process": 1234,
  "state": "{state}",
  "updated": "2026-01-31T12:00:00.1234567Z",
  "mods": [
    {{ "id": "a.b", "name": "B", "version": "1.0.0", "state": "loaded", "problem": null }},
    {{ "id": "a.c", "name": "C", "version": "1.0.0", "state": "failed", "problem": "no class" }}
  ],
  "errors": [
    {{ "source": "runtime", "text": "No mod was loaded.", "time": "2026-01-31T12:00:00Z" }},
    {{ "source": "a.c", "text": "x", "time": "2026-01-31T12:00:00Z" }}
  ]
}}"#
        )
    }

    #[test]
    fn the_phase_follows_the_file_and_the_process() {
        let (folder, mut session) = session();
        let path = folder.path().join("session.json");
        let mut phase = |state: Option<&str>, alive: bool| {
            if let Some(state) = state {
                std::fs::write(&path, state).unwrap();
            }
            session.poll_with(|process| alive && process == 1234, || alive, Instant::now());
            session.phase()
        };
        assert_eq!(phase(None, false), Phase::Waiting);
        assert_eq!(phase(None, true), Phase::Waiting);
        assert_eq!(
            phase(Some(&session_file("starting")), true),
            Phase::Starting
        );
        assert_eq!(phase(Some(&session_file("running")), true), Phase::Running);
        assert_eq!(
            phase(Some("{ half"), true),
            Phase::Running,
            "the last status stays"
        );
        assert_eq!(phase(None, false), Phase::Crashed);
        assert_eq!(phase(Some(&session_file("closed")), false), Phase::Closed);
        let status = session.status().unwrap();
        assert_eq!(status.mods[1].problem.as_deref(), Some("no class"));
        assert_eq!(
            (status.mods[0].state, status.errors.len()),
            (ModState::Loaded, 2)
        );
        assert_eq!(session.reason(), None, "there were mods");
    }

    fn session() -> (tempfile::TempDir, Session) {
        let folder = tempfile::tempdir().unwrap();
        let file = |name| folder.path().join(name);
        let session = Session::new(file("session.json"), &file("x.log"), file("bootstrap.log"));
        (folder, session)
    }

    /// The phase some seconds after the start of the game.
    fn phase_after(session: &mut Session, start: Instant, seconds: u64, alive: bool) -> Phase {
        let now = start + Duration::from_secs(seconds);
        session.poll_with(|_| alive, || alive, now);
        session.phase()
    }

    #[test]
    fn a_game_that_ends_before_the_runtime_starts_has_crashed() {
        let (_folder, mut session) = session();
        let start = Instant::now();
        assert_eq!(phase_after(&mut session, start, 0, true), Phase::Waiting);
        assert_eq!(phase_after(&mut session, start, 5, false), Phase::Crashed);
        assert_eq!(phase_after(&mut session, start, 90, false), Phase::Crashed);
    }

    #[test]
    fn a_game_without_a_sign_of_the_runtime_runs_without_mods() {
        let (folder, mut session) = session();
        let start = Instant::now();
        // Steam may take as long as it wants. Only the time of the game counts.
        assert_eq!(phase_after(&mut session, start, 500, false), Phase::Waiting);
        assert_eq!(phase_after(&mut session, start, 600, true), Phase::Waiting);
        assert_eq!(phase_after(&mut session, start, 629, true), Phase::Waiting);
        assert_eq!(phase_after(&mut session, start, 630, true), Phase::Failed);
        assert_eq!(session.reason(), None);
        // A very slow computer.
        std::fs::write(folder.path().join("session.json"), session_file("running")).unwrap();
        assert_eq!(phase_after(&mut session, start, 640, true), Phase::Running);

        let (_folder, mut session) = self::session();
        phase_after(&mut session, start, 0, true);
        phase_after(&mut session, start, 40, true);
        assert_eq!(
            phase_after(&mut session, start, 41, false),
            Phase::Closed,
            "no mod did this"
        );
        assert_eq!(phase_after(&mut session, start, 42, false), Phase::Closed);
    }

    #[test]
    fn the_loader_says_why_there_are_no_mods() {
        let (folder, mut session) = session();
        let start = Instant::now();
        let refusal = "cannot load C:\\x.dll (Windows error 126)";
        let line = format!("[bootstrap 0.1.0] {refusal}; the game runs without mods\n");
        append(&folder.path().join("bootstrap.log"), &line);
        assert_eq!(phase_after(&mut session, start, 1, true), Phase::Failed);
        assert_eq!(session.reason(), Some(refusal));
        assert_eq!(phase_after(&mut session, start, 2, false), Phase::Closed);

        let (folder, mut session) = self::session();
        append(
            &folder.path().join("bootstrap.log"),
            "[bootstrap 0.1.0] loader started\n",
        );
        assert_eq!(phase_after(&mut session, start, 1, true), Phase::Waiting);
        append(
            &folder.path().join("x.log"),
            "12:34:56.789 error [loader] it was changed.\n",
        );
        phase_after(&mut session, start, 2, true);
        assert_eq!(phase_after(&mut session, start, 3, true), Phase::Failed);
        assert_eq!(session.reason(), Some("it was changed."));
    }

    #[test]
    fn a_game_that_still_runs_is_found_again() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::new(folder.path()).unwrap();
        let write = |path: PathBuf, text: &str| {
            files::write_atomic(&path, text.as_bytes()).unwrap();
            std::thread::sleep(Duration::from_millis(20));
        };
        // Whether the game runs, and its process.
        let runs = |instance: &str, game: Option<u32>| {
            let is_alive = |process| game == Some(process);
            Session::running_with(&home, instance, is_alive, || game.is_some()).is_some()
        };
        assert!(!runs("main", Some(1234)), "it was never started");
        write(home.launch_file("main"), "");
        assert!(!runs("main", None));
        assert!(runs("main", Some(1234)), "it says nothing yet");
        write(home.session("main"), &session_file("running"));
        assert!(runs("main", Some(1234)));
        assert!(!runs("main", Some(99)), "that is a later game");
        write(home.launch_file("other"), "");
        assert!(runs("other", Some(99)));
        assert!(runs("main", Some(1234)), "its process is there");
    }

    /// The runtime then never writes that the game was closed.
    #[test]
    fn a_game_whose_runtime_gave_up_ends_too() {
        let (folder, mut session) = session();
        let start = Instant::now();
        std::fs::write(folder.path().join("session.json"), session_file("failed")).unwrap();
        assert_eq!(phase_after(&mut session, start, 1, true), Phase::Failed);
        assert_eq!(phase_after(&mut session, start, 2, true), Phase::Failed);
        assert_eq!(phase_after(&mut session, start, 3, false), Phase::Closed);
        assert_eq!(
            session.reason(),
            Some("No mod was loaded."),
            "not what a mod reported"
        );
    }

    #[test]
    fn the_last_start_still_says_why_it_had_no_mods() {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::new(folder.path()).unwrap();
        let write = |path: PathBuf, text: &str| {
            files::write_atomic(&path, text.as_bytes()).unwrap();
            // Two files written at once can have the same time.
            std::thread::sleep(Duration::from_millis(20));
        };
        let last = |instance: &str| {
            let session = Session::last_without_mods(&home, instance)?;
            assert_eq!(session.phase(), Phase::Closed);
            session.reason().map(str::to_owned)
        };
        write(
            home.log("main"),
            "12:34:56.789 error [loader] of a deleted instance\n",
        );
        assert_eq!(last("main"), None, "it was never started");
        std::fs::remove_file(home.log("main")).unwrap();

        write(home.launch_file("main"), "");
        write(
            home.bootstrap_log(),
            "[bootstrap 0.1.0] no loader; the game runs without mods\n",
        );
        assert_eq!(last("main").as_deref(), Some("no loader"));
        assert_eq!(
            logs(&home, "main"),
            [home.bootstrap_log(), home.log("main")]
        );
        assert_eq!(last("other"), None);
        write(home.launch_file("other"), "");
        assert_eq!(last("main"), None, "that log is about another instance now");
        assert_eq!(logs(&home, "main"), [home.log("main")]);

        write(
            home.log("main"),
            "12:34:56.789 error [loader] it was changed.\n",
        );
        assert_eq!(last("main").as_deref(), Some("it was changed."));
        for state in ["running", "closed"] {
            write(home.session("main"), &session_file(state));
            assert_eq!(last("main"), None, "{state}");
        }
        write(home.session("main"), &session_file("failed"));
        assert_eq!(last("main").as_deref(), Some("No mod was loaded."));
    }

    #[test]
    fn the_log_of_version_dll_is_read_too() {
        let (_folder, path, mut reader) = log_file();
        append(&path, "[bootstrap 0.1.0] loader started\n");
        append(
            &path,
            "[bootstrap 0.1.0] cannot load x; the game runs without mods\n",
        );
        reader.read();
        let entries = reader.read();
        assert_eq!(entries[0].level, Level::Error);
        assert_eq!(
            texts(entries),
            ["bootstrap: cannot load x; the game runs without mods"]
        );
    }
}
