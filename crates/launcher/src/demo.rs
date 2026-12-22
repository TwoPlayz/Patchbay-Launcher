//! `--demo <folder>`: the whole program without a network and without the game.
//!
//! The folder gets its own Patchbay folder, a registry with invented mods, and files that only look
//! like Steam and the game. Everything else is real: signatures, packages, plans, checks.

mod art;
mod mods;

use crate::backend::{Backend, VERSION};
use crate::platform::{Follow, Platform, Seen};
use crate::prepare::{Prepare, Target};
use mods::MODS;
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::files::{create_folder, write_atomic};
use patchbay_core::home::Settings;
use patchbay_core::instance::{Change, Instances};
use patchbay_core::launch::{Components, Phase, Prepared, Status};
use patchbay_core::package::PackageSource;
use patchbay_core::registry::{
    self, Advisory, Compatibility, Danger, Fetch, Publisher, Release, Reply, SecretKey, Source,
    Timestamp,
};
use patchbay_core::sandbox::WayOut;
use patchbay_core::steam::{APP_ID, GAME_EXE, Game, Steam, hash_build};
use patchbay_core::{Home, ManifestFile, ModId, Requirement, Task, Version};
use patchbay_plan::{ModEntry, Mode, Plan};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// The mod whose start fails, so that this can be seen as well.
const FAILING: &str = "tess.crowd_meter";
/// The mod the check before the start refuses. The registry does not know that yet.
const UNFIT: &str = "jo_m.session_stats";
/// The mod that is refused if it comes from a file, because it goes to the internet without
/// Patchbay.
const SILENT: &str = "lou.quiet_menu";
const LOCAL: &str = "me.my_first_mod";

/// Opens the demo in a folder, and fills the folder the first time.
pub fn open(folder: &Path) -> Result<Backend, Vec<Diagnostic>> {
    let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_owned());
    let one = |problem| vec![problem];
    let home = Home::new(folder.join("home")).map_err(one)?;
    let platform = DemoPlatform {
        steam: folder.join("steam"),
        is_running: Arc::new(AtomicBool::new(false)),
    };
    let backend = Backend::new(home, Box::new(platform), Box::new(DemoPrepare));
    // The settings are written last, so a demo that was interrupted is filled again.
    if !backend.home.settings_file().exists() {
        for part in ["home", "registry", "steam", "mods"] {
            let _ = std::fs::remove_dir_all(folder.join(part));
        }
        fill(&folder, &backend)?;
    }
    Ok(backend)
}

fn fill(folder: &Path, backend: &Backend) -> Result<(), Vec<Diagnostic>> {
    let one = |problem| vec![problem];
    let game = write_steam(&folder.join("steam")).map_err(one)?;
    write_components(&backend.components).map_err(one)?;
    let build = hash_build(&game, &backend.home.hash_cache(), Task::quiet())
        .map_err(one)?
        .id();

    let registry = folder.join("registry");
    let key = SecretKey::generate().map_err(one)?;
    write_registry(&registry, &folder.join("mods"), &key, &build)?;

    let mut settings = Settings {
        registry: Some(registry.to_string_lossy().into_owned()),
        registry_keys: vec![key.public().to_string()],
        instance: Some("main".to_owned()),
        ..Settings::default()
    };
    let address = crate::backend::RegistryAddress::of(&settings).expect("it was just set");
    let shop = backend.shop(&address, Task::quiet()).map_err(one)?;

    let local = folder.join("mods").join(LOCAL);
    mods::write_local(&local, LOCAL).map_err(one)?;
    let add = |id: &str, version: &str| Change::Add {
        id: id.parse().expect("the ids are valid"),
        version: version.parse().expect("the versions are valid"),
    };
    let instances: [(&str, Vec<Change>); 3] = [
        (
            "main",
            vec![
                add("ann_k.neon_frets", "=1.1.0"),
                add("ravi.double_notes", "*"),
                add(FAILING, "*"),
                add("mika.practice_loop", "*"),
                add("kit.big_note_text", "*"),
                add("juno.photo_mode", "*"),
                Change::AddLocal(local),
            ],
        ),
        (
            "friday-band",
            vec![
                add("ravi.double_notes", "*"),
                add("ravi.strict_timing", "*"),
            ],
        ),
        (
            "practice",
            vec![
                add("mika.practice_loop", "*"),
                add("sam_t.latency_helper", "*"),
            ],
        ),
    ];
    let catalog = Some(&shop.catalog);
    let all = Instances::new(&backend.home);
    for (name, changes) in instances {
        all.create(name).map_err(one)?;
        // One after the other: a new mod may not pull an older choice along.
        for change in changes {
            let instance = all.open(name).map_err(one)?;
            let planned =
                backend.plan(&instance, &[change], catalog, Some(&build), Task::quiet())?;
            backend
                .apply(&planned, catalog, Some(&build), Task::quiet())
                .map_err(one)?;
        }
    }
    let photo: ModId = "juno.photo_mode".parse().expect("the id is valid");
    let main = all.open("main").map_err(one)?;
    let off = backend.plan(
        &main,
        &[Change::Disable(photo)],
        catalog,
        None,
        Task::quiet(),
    )?;
    backend
        .apply(&off, catalog, None, Task::quiet())
        .map_err(one)?;
    create_folder(&main.data().join("mika.practice_loop")).map_err(one)?;

    settings.other = toml::Table::new();
    settings.save(&backend.home).map_err(one)
}

/// Returns the folder of the game.
fn write_steam(steam: &Path) -> Result<PathBuf, Diagnostic> {
    let apps = steam.join("steamapps");
    let game = apps.join("common").join("STAGE TOUR");
    let metadata = game
        .join("StageTour_Data")
        .join("il2cpp_data")
        .join("Metadata");
    write_atomic(
        &steam.join("steam.exe"),
        b"not a program, only for the demo",
    )?;
    let escaped = steam.to_string_lossy().replace('\\', "\\\\");
    let folders = format!("\"libraryfolders\"\n{{\n\"0\"\n{{\n\"path\" \"{escaped}\"\n}}\n}}\n");
    write_atomic(&apps.join("libraryfolders.vdf"), folders.as_bytes())?;
    let record = format!(
        "\"AppState\"\n{{\n\"appid\" \"{APP_ID}\"\n\"StateFlags\" \"4\"\n\"installdir\" \"STAGE TOUR\"\n\
         \"buildid\" \"27382270\"\n}}\n"
    );
    write_atomic(
        &apps.join(format!("appmanifest_{APP_ID}.acf")),
        record.as_bytes(),
    )?;
    write_atomic(&game.join(GAME_EXE), b"not a program, only for the demo")?;
    write_atomic(&game.join("GameAssembly.dll"), b"demo code")?;
    write_atomic(&metadata.join("global-metadata.dat"), b"demo metadata")?;
    Ok(game)
}

fn write_components(components: &Components) -> Result<(), Diagnostic> {
    for path in [
        components.runtime(),
        components.api(),
        components.game_api(),
    ] {
        write_atomic(&path, &mods::managed_dll("demo"))?;
    }
    write_atomic(&components.loader(), b"demo")?;
    write_atomic(&components.proxy(), b"demo patchbay_loader_start")?;
    write_atomic(&components.dotnet().join("coreclr.dll"), b"demo")?;
    let library = components.dotnet().join("System.Private.CoreLib.dll");
    write_atomic(&library, &mods::managed_dll("System.Private.CoreLib"))
}

fn write_registry(
    registry: &Path,
    work: &Path,
    key: &SecretKey,
    build: &str,
) -> Result<(), Vec<Diagnostic>> {
    let one = |problem| vec![problem];
    let now = SystemTime::now();
    let publisher = Publisher::create(registry, "Demo registry", None, now.into()).map_err(one)?;
    publisher
        .add_game(build, "27382270", "1.4.2", b"demo index")
        .map_err(one)?;
    for entry in &MODS {
        let id: ModId = entry.id.parse().expect("the ids are valid");
        for (age, version) in entry.versions {
            let source = work.join(entry.id).join(version);
            mods::write(&source, entry, version).map_err(one)?;
            let package = work.join(format!("{}-{version}.patchbay", entry.id));
            PackageSource::from_folder(&source)?.write(&package, Task::quiet())?;
            let release = Release {
                trust: entry.trust,
                games: Default::default(),
                published: Timestamp::from(now - DAY * *age),
            };
            let published = publisher.publish(&package, release, Task::quiet())?;
            let result = match entry.broken {
                _ if !entry.is_tested => continue,
                Some(reason) => Compatibility::Broken {
                    reason: reason.to_owned(),
                },
                None => Compatibility::Works,
            };
            let version = &published.manifest.version;
            publisher
                .set_compatibility(build, &id, version, result)
                .map_err(one)?;
        }
    }
    let old: ModId = "rumi.golden_notes".parse().expect("the id is valid");
    publisher
        .yank(&old, &Version::new(1, 0, 0), true)
        .map_err(one)?;
    let withdrawn = Advisory {
        id: "bo_w.hud_tweaks".parse().expect("the id is valid"),
        versions: "<1.1.0"
            .parse::<Requirement>()
            .expect("the requirement is valid"),
        reason: "It could delete the settings of other mods.".to_owned(),
        severity: Danger::Moderate,
        published: now.into(),
    };
    publisher.revoke(withdrawn).map_err(one)?;
    // Long enough that nobody ever sees an expired demo.
    publisher.sign(key, now.into(), DAY * 3650).map_err(one)?;
    Ok(())
}

/// Plays the parts of Steam, the game and the network.
struct DemoPlatform {
    steam: PathBuf,
    is_running: Arc<AtomicBool>,
}

impl Platform for DemoPlatform {
    fn steam(&self) -> Result<Steam, Diagnostic> {
        Ok(Steam::at(&self.steam))
    }

    fn start(
        &self,
        prepared: &Prepared,
        _steam: &Steam,
        _game: &Game,
        home: &Home,
    ) -> Result<Box<dyn Follow>, Diagnostic> {
        prepared.write(home)?;
        let Mode::Play(play) = &prepared.plan.mode else {
            return Err(Diagnostic::new(
                &codes::LAUNCH_FAILED,
                "this plan does not start a game",
            ));
        };
        let mods = play
            .mods
            .iter()
            .map(|m| [m.id.clone(), m.name.clone(), m.version.clone()])
            .collect();
        write_atomic(&home.bootstrap_log(), b"[bootstrap 0.1.0] loader started\n")?;
        self.is_running.store(true, Ordering::Relaxed);
        Ok(Box::new(DemoGame {
            started: Instant::now(),
            mods,
            log: prepared.plan.log.clone(),
            lines: 0,
            is_running: self.is_running.clone(),
        }))
    }

    fn start_without_mods(&self, _steam: &Steam) -> Result<(), Diagnostic> {
        Ok(())
    }

    fn is_running(&self) -> bool {
        self.is_running.load(Ordering::Relaxed)
    }

    fn stop(&self) -> Result<(), Diagnostic> {
        // Closing takes a moment.
        std::thread::sleep(Duration::from_millis(700));
        self.is_running.store(false, Ordering::Relaxed);
        Ok(())
    }

    fn open_registry(&self, location: &str) -> Result<Box<dyn Source>, Diagnostic> {
        Ok(Box::new(SlowSource(registry::open_source(location)?)))
    }

    fn opens_windows(&self) -> bool {
        // Folders and file dialogs are harmless, but a test must not open them.
        !cfg!(test) && std::env::var_os("PATCHBAY_NO_WINDOWS").is_none()
    }
}

/// A game that loads its mods one by one and is closed after a while.
struct DemoGame {
    started: Instant,
    /// Id, name and version.
    mods: Vec<[String; 3]>,
    log: PathBuf,
    /// How many lines the log has.
    lines: usize,
    is_running: Arc<AtomicBool>,
}

impl DemoGame {
    const FIRST_FRAME: Duration = Duration::from_millis(1500);
    const PER_MOD: Duration = Duration::from_millis(250);
    const END: Duration = Duration::from_secs(120);

    /// What the log says, each line with the time it appears.
    fn script(&self) -> Vec<(Duration, &'static str, String, String)> {
        let second = Duration::from_secs(1);
        let mut lines = vec![
            (
                second,
                "info ",
                "loader".into(),
                format!("Patchbay {VERSION} starting"),
            ),
            (
                second,
                "debug",
                "loader".into(),
                "verified the hashes of all files".into(),
            ),
            (
                Self::FIRST_FRAME,
                "info ",
                "runtime".into(),
                "first frame, loading mods".into(),
            ),
        ];
        for (index, [id, name, version]) in self.mods.iter().enumerate() {
            let time = Self::FIRST_FRAME + Self::PER_MOD * (index as u32 + 1);
            if id == FAILING {
                let what = "MissingMethodException: CrowdManager.GetMood";
                let details =
                    format!("System.{what}\n    at CrowdMeter.OnLoad() in CrowdMeter.cs:42");
                lines.push((time, "debug", id.clone(), details));
                let text = format!(
                    "{name} {version} was not loaded.\n    It could not be started. {what}"
                );
                lines.push((time, "error", id.clone(), text));
            } else {
                lines.push((
                    time,
                    "info ",
                    id.clone(),
                    format!("{name} {version} is ready"),
                ));
            }
        }
        let end = Self::FIRST_FRAME + Self::PER_MOD * (self.mods.len() as u32 + 1);
        let slow = "OnUpdate took 14.2 ms, which costs frames".to_owned();
        lines.push((end, "warn ", "mika.practice_loop".into(), slow));
        lines.push((
            end,
            "info ",
            "runtime".into(),
            "the score upload is blocked".into(),
        ));
        lines
    }

    fn status(&self, state: &str, elapsed: Duration) -> Option<Status> {
        let mods: Vec<_> = self
            .mods
            .iter()
            .enumerate()
            .map(|(index, [id, name, version])| {
                let is_done = elapsed >= Self::FIRST_FRAME + Self::PER_MOD * (index as u32 + 1);
                let (state, problem) = match (is_done, id == FAILING) {
                    (false, _) => ("waiting", None),
                    (true, false) => ("loaded", None),
                    (true, true) => (
                        "failed",
                        Some("The game has no method `CrowdManager.GetMood` any more."),
                    ),
                };
                serde_json::json!({
                    "id": id, "name": name, "version": version, "state": state, "problem": problem
                })
            })
            .collect();
        let status = serde_json::json!({
            "process": 1, "state": state, "mods": mods, "errors": []
        });
        serde_json::from_value(status).ok()
    }
}

impl Follow for DemoGame {
    fn poll(&mut self) -> Seen {
        let elapsed = self.started.elapsed();
        let script = self.script();
        let mut text = String::new();
        for (time, level, source, message) in script.iter().skip(self.lines) {
            if *time > elapsed {
                break;
            }
            let clock = Duration::from_secs(20 * 3600 + 15 * 60) + *time;
            let seconds = clock.as_secs();
            text.push_str(&format!(
                "{:02}:{:02}:{:02}.{:03} {level} [{source}] {message}\n",
                seconds / 3600,
                seconds / 60 % 60,
                seconds % 60,
                clock.subsec_millis()
            ));
            self.lines += 1;
        }
        if !text.is_empty() {
            let _ = std::fs::create_dir_all(self.log.parent().unwrap_or(Path::new(".")));
            let _ = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&self.log)
                .and_then(|mut file| file.write_all(text.as_bytes()));
        }
        if elapsed > Self::END || !self.is_running.load(Ordering::Relaxed) {
            self.is_running.store(false, Ordering::Relaxed);
            Seen::new(Phase::Closed, self.status("closed", elapsed))
        } else if elapsed > Self::FIRST_FRAME {
            Seen::new(Phase::Running, self.status("running", elapsed))
        } else if elapsed > Self::FIRST_FRAME / 2 {
            Seen::new(Phase::Starting, self.status("starting", elapsed))
        } else {
            Seen::new(Phase::Waiting, None)
        }
    }
}

struct DemoPrepare;

impl Prepare for DemoPrepare {
    fn prepare(&self, target: &Target, _game: &Path, task: Task) -> Result<(), Diagnostic> {
        for second in 0..20 {
            task.step("Analysing the game", second / 10, None)?;
            std::thread::sleep(Duration::from_millis(80));
        }
        write_atomic(
            &target.home.bindings(target.build),
            &mods::managed_dll("StageTour"),
        )
    }

    fn renew(&self, _target: &Target, _task: Task) -> Result<bool, Diagnostic> {
        Ok(false)
    }

    fn check(&self, _target: &Target, plan: &Plan) -> Vec<Diagnostic> {
        let Mode::Play(play) = &plan.mode else {
            return Vec::new();
        };
        let unfit = play.mods.iter().filter(|entry| entry.id == UNFIT);
        let explain = |ModEntry { name, version, .. }: &ModEntry| {
            let message = format!("{name} {version} does not fit this version of the game");
            Diagnostic::new(&codes::MOD_INCOMPATIBLE, message)
                .help(format!(
                    "update {name}, or switch it off until there is an update"
                ))
                .note("PB2002: `ScoreManager` has no member `NotesHit`")
        };
        unfit.map(explain).collect()
    }

    fn look_into(
        &self,
        target: &Target,
        subject: &Path,
        _others: &[PathBuf],
    ) -> Option<Vec<Diagnostic>> {
        let is_known = target.home.bindings(target.build).exists();
        let manifest = ManifestFile::read(subject)
            .ok()
            .filter(|_| is_known)?
            .manifest;
        let problem = (manifest.id.as_str() == SILENT).then(|| {
            let (name, version, way) = (manifest.name, manifest.version, WayOut::Network);
            let message = format!("{name} {version} is not allowed: it {}", way.description());
            Diagnostic::new(&codes::OUTSIDE_NETWORK, message)
        });
        Some(problem.into_iter().collect())
    }
}

/// As fast as a usual connection, so that progress can be seen and cancelled.
struct SlowSource(Box<dyn Source>);

impl Source for SlowSource {
    fn get(&self, fetch: &Fetch, out: &mut dyn Write, task: Task) -> Result<Reply, Diagnostic> {
        struct Slow<'a>(&'a mut dyn Write);
        impl Write for Slow<'_> {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                std::thread::sleep(Duration::from_micros(bytes.len() as u64 / 5));
                self.0.write(bytes)
            }
            fn flush(&mut self) -> std::io::Result<()> {
                self.0.flush()
            }
        }
        self.0.get(fetch, &mut Slow(out), task)
    }
}
