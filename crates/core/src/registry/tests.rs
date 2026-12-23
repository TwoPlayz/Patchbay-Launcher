use super::*;
use crate::diagnostic::Diagnostic;
use crate::package::Unpacked;
use crate::task::Task;
use crate::testing;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

fn start() -> Timestamp {
    "2026-12-21T12:00:00Z".parse().unwrap()
}

/// A registry with some mods, and a client that has never seen it.
struct Setup {
    folder: TempDir,
    key: SecretKey,
    publisher: Publisher,
}

impl Setup {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let publisher =
            Publisher::create(&folder.path().join("v1"), "Test", None, start()).unwrap();
        let setup = Self {
            folder,
            key: SecretKey::generate().unwrap(),
            publisher,
        };
        setup.publish("ann.skins", "1.0.0", "");
        setup.publish("ann.skins", "1.1.0", "");
        setup.publish(
            "bob.highway",
            "0.1.0",
            "[dependencies]\n\"ann.skins\" = \"^1\"",
        );
        setup.sign();
        setup
    }

    fn root(&self) -> PathBuf {
        self.folder.path().join("v1")
    }

    fn publish(&self, id: &str, version: &str, extra: &str) -> VersionEntry {
        let package = testing::package(self.folder.path(), id, version, extra);
        self.publisher
            .publish(&package, release(), Task::quiet())
            .unwrap()
    }

    fn sign(&self) -> Root {
        self.publisher.sign(&self.key, start(), 14 * DAY).unwrap()
    }

    fn client(&self) -> Client {
        self.client_for(Box::new(FolderSource::new(&self.root()).unwrap()))
    }

    fn client_for(&self, source: Box<dyn Source>) -> Client {
        Client::new(
            source,
            vec![self.key.public()],
            self.folder.path().join("client"),
        )
    }

    fn cache(&self) -> PathBuf {
        self.folder.path().join("cache")
    }
}

fn release() -> Release {
    Release {
        trust: Trust::Checked,
        games: BTreeMap::new(),
        published: start(),
    }
}

fn id(text: &str) -> ModId {
    text.parse().unwrap()
}

fn code<T>(result: Result<T, Diagnostic>) -> &'static str {
    match result {
        Ok(_) => "ok",
        Err(problem) => problem.code.id,
    }
}

#[test]
fn round_trip_from_package_to_unpacked_mod() {
    let setup = Setup::new();
    let task = Task::quiet();
    let catalog = setup.client().refresh(start(), task).unwrap();
    assert_eq!(catalog.info(task).unwrap().name, "Test");

    let mods = catalog.mods(task).unwrap();
    let listed: Vec<_> = mods
        .iter()
        .map(|m| format!("{} {}", m.id, m.latest))
        .collect();
    assert_eq!(listed, ["ann.skins 1.1.0", "bob.highway 0.1.0"]);
    assert_eq!(
        catalog.icon(&mods[0].icon, task).unwrap(),
        testing::png(256, 256)
    );

    let versions = catalog.versions(&id("ann.skins"), task).unwrap().unwrap();
    assert_eq!(versions.versions.len(), 2);
    let entry = &versions.versions[1];
    assert_eq!(catalog.readme(&entry.readme, task).unwrap(), "# ann.skins");
    assert_eq!(catalog.versions(&id("ann.unknown"), task).unwrap(), None);

    let unpacked = catalog.install(entry, &setup.cache(), task).unwrap();
    assert_eq!(unpacked.manifest, entry.manifest);
    unpacked.verify(task).unwrap();
    assert!(
        Unpacked::open(&setup.cache(), &entry.sha256)
            .unwrap()
            .is_some()
    );
}

#[test]
fn what_was_loaded_once_works_offline() {
    let setup = Setup::new();
    let task = Task::quiet();
    assert!(setup.client().cached(start()).is_none());
    setup
        .client()
        .refresh(start(), task)
        .unwrap()
        .mods(task)
        .unwrap();
    fs::remove_dir_all(setup.root()).unwrap();
    fs::create_dir(setup.root()).unwrap();

    let client = setup.client();
    assert_eq!(code(client.refresh(start(), task)), "PB5101");
    let catalog = client.cached(start()).unwrap();
    assert_eq!(catalog.mods(task).unwrap().len(), 2);
    assert!(!catalog.is_expired());
    assert_eq!(code(catalog.games(task)), "ok");
    assert_eq!(
        code(catalog.versions(&id("ann.skins"), task)),
        "PB5101",
        "this was never loaded"
    );
    assert!(client.cached(start().plus(15 * DAY)).unwrap().is_expired());
}

#[test]
fn a_wrong_signature_is_refused() {
    let setup = Setup::new();
    let task = Task::quiet();
    let other = SecretKey::generate().unwrap();
    let source = || Box::new(FolderSource::new(&setup.root()).unwrap());
    let client = |keys| Client::new(source(), keys, setup.folder.path().join("other"));
    assert_eq!(
        code(client(vec![other.public()]).refresh(start(), task)),
        "PB5102"
    );
    assert_eq!(code(client(vec![]).refresh(start(), task)), "PB5102");
    // While keys are being changed, either one is enough.
    assert_eq!(
        code(client(vec![other.public(), setup.key.public()]).refresh(start(), task)),
        "ok"
    );

    for (file, change) in [
        ("root.json", "1000000"),
        ("root.json.sig", "00"),
        ("root.json.sig", ""),
        ("root.json.sig", "not hexadecimal"),
    ] {
        let path = setup.root().join(file);
        let good = fs::read_to_string(&path).unwrap();
        let bad = if file == "root.json" {
            good.replacen("\"serial\": 1", &format!("\"serial\": {change}"), 1)
        } else {
            change.to_owned()
        };
        assert_ne!(good, bad);
        fs::write(&path, bad).unwrap();
        assert_eq!(
            code(setup.client().refresh(start(), task)),
            "PB5102",
            "{file} {change}"
        );
        fs::write(&path, good).unwrap();
    }
    assert!(
        setup.client().cached(start()).is_none(),
        "nothing wrong was stored"
    );
}

#[test]
fn a_changed_document_is_refused_although_the_root_is_right() {
    let setup = Setup::new();
    let task = Task::quiet();
    let path = setup.root().join("advisories.json");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replace("[]", "[ ]")).unwrap();
    let refresh = || setup.client().refresh(start(), task);
    assert_eq!(code(refresh()), "PB5107", "even a longer file is stopped");
    fs::write(&path, text.replace("1", "2")).unwrap();
    assert_eq!(code(refresh()), "PB5105");
    assert!(
        setup.client().cached(start()).is_none(),
        "an incomplete state is not remembered"
    );
    fs::write(&path, text).unwrap();
    assert_eq!(code(refresh()), "ok");
}

#[test]
fn old_data_is_refused() {
    let setup = Setup::new();
    let task = Task::quiet();
    let copy = |name: &str| fs::read(setup.root().join(name)).unwrap();
    let old = (copy("root.json"), copy("root.json.sig"));
    let client = setup.client();
    client.refresh(start(), task).unwrap();

    setup
        .publisher
        .yank(&id("ann.skins"), &Version::new(1, 1, 0), true)
        .unwrap();
    assert_eq!(setup.sign().serial, 2);
    let catalog = client.refresh(start(), task).unwrap();
    assert_eq!(catalog.mods(task).unwrap()[0].latest, Version::new(1, 0, 0));

    // A correctly signed but older state.
    fs::write(setup.root().join("root.json"), &old.0).unwrap();
    fs::write(setup.root().join("root.json.sig"), &old.1).unwrap();
    assert_eq!(code(client.refresh(start(), task)), "PB5104");
    assert_eq!(client.cached(start()).unwrap().root().serial, 2);

    // Two different states with the same number.
    setup
        .publisher
        .yank(&id("ann.skins"), &Version::new(1, 1, 0), false)
        .unwrap();
    assert_eq!(setup.sign().serial, 2);
    assert_eq!(code(client.refresh(start(), task)), "PB5104");
}

#[test]
fn expired_data_is_refused() {
    let setup = Setup::new();
    let task = Task::quiet();
    let client = setup.client();
    assert_eq!(code(client.refresh(start().plus(13 * DAY), task)), "ok");
    assert_eq!(code(client.refresh(start().plus(14 * DAY), task)), "PB5103");
}

#[test]
fn a_replaced_package_is_never_unpacked() {
    let setup = Setup::new();
    let task = Task::quiet();
    let catalog = setup.client().refresh(start(), task).unwrap();
    let versions = catalog
        .versions(&id("ann.skins"), task)
        .unwrap()
        .unwrap()
        .versions;
    let path = |entry: &VersionEntry| setup.root().join(&entry.url);
    let mut changed = fs::read(path(&versions[1])).unwrap();
    changed[100] ^= 1;
    fs::write(path(&versions[1]), changed).unwrap();
    assert_eq!(
        code(catalog.install(&versions[1], &setup.cache(), task)),
        "PB5105"
    );
    fs::write(path(&versions[1]), vec![0; versions[1].size as usize + 1]).unwrap();
    assert_eq!(
        code(catalog.install(&versions[1], &setup.cache(), task)),
        "PB5107"
    );
    fs::remove_file(path(&versions[1])).unwrap();
    assert_eq!(
        code(catalog.install(&versions[1], &setup.cache(), task)),
        "PB5101"
    );
    assert!(!setup.cache().exists());
    let leftovers = fs::read_dir(setup.folder.path().join("client"))
        .unwrap()
        .flatten();
    assert!(
        !leftovers
            .into_iter()
            .any(|e| e.file_name().to_string_lossy().starts_with(".work"))
    );
}

#[test]
fn an_entry_that_lies_about_its_package_is_refused() {
    let setup = Setup::new();
    let task = Task::quiet();
    let path = setup.root().join("mods/ann.skins.json");
    // The maintainers' own documents say something else about the mod than its package.
    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, text.replace("A test", "Harmless")).unwrap();
    setup.sign();
    let catalog = setup.client().refresh(start(), task).unwrap();
    let entry = &catalog
        .versions(&id("ann.skins"), task)
        .unwrap()
        .unwrap()
        .versions[0];
    assert_eq!(code(catalog.install(entry, &setup.cache(), task)), "PB1111");
}

#[test]
fn versions_from_the_future_do_not_hide_the_others() {
    let setup = Setup::new();
    let task = Task::quiet();
    let path = setup.root().join("mods/ann.skins.json");
    let mut list: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    let mut newer = list["versions"][1].clone();
    newer["manifest"]["side"] = "telepathic".into();
    let mut foreign = list["versions"][1].clone();
    foreign["manifest"]["id"] = "eve.other".into();
    // From times when mods could ask for more than the game.
    let mut asks = list["versions"][1].clone();
    asks["manifest"]["code"]["abilities"] = serde_json::json!(["files"]);
    let mut hidden = list["versions"][1].clone();
    hidden["abilities"] = serde_json::json!(["native"]);
    let versions = list["versions"].as_array_mut().unwrap();
    versions.extend([newer, foreign, asks, hidden]);

    // Sign by hand; the publisher itself refuses to work with entries it does not understand.
    fs::write(&path, serde_json::to_vec(&list).unwrap()).unwrap();
    assert_eq!(
        code(setup.publisher.sign(&setup.key, start(), DAY)),
        "PB5106"
    );
    let mut root: Root =
        serde_json::from_slice(&fs::read(setup.root().join("root.json")).unwrap()).unwrap();
    let content = fs::read(&path).unwrap();
    let file = FileRef {
        sha256: crate::files::sha256(&content),
        size: content.len() as u64,
    };
    root.files.insert("mods/ann.skins.json".into(), file);
    let root = serde_json::to_vec(&root).unwrap();
    fs::write(setup.root().join("root.json.sig"), setup.key.sign(&root)).unwrap();
    fs::write(setup.root().join("root.json"), root).unwrap();

    let catalog = setup.client().refresh(start(), task).unwrap();
    assert_eq!(
        catalog
            .versions(&id("ann.skins"), task)
            .unwrap()
            .unwrap()
            .versions
            .len(),
        2
    );
}

#[test]
fn another_format_asks_for_an_update() {
    let setup = Setup::new();
    let path = setup.root().join("root.json");
    let root = fs::read_to_string(&path)
        .unwrap()
        .replacen("\"format\": 1", "\"format\": 2", 1);
    fs::write(&path, &root).unwrap();
    fs::write(
        setup.root().join("root.json.sig"),
        setup.key.sign(root.as_bytes()),
    )
    .unwrap();
    let problem = setup
        .client()
        .refresh(start(), Task::quiet())
        .err()
        .unwrap();
    assert_eq!(problem.code.id, "PB5106");
    assert!(problem.message.contains("format 2"), "{problem}");
}

#[test]
fn published_versions_never_change() {
    let setup = Setup::new();
    let task = Task::quiet();
    let same = setup.folder.path().join("ann.skins-1.0.0.patchbay");
    assert!(
        setup.publisher.publish(&same, release(), task).is_ok(),
        "the same file is no change"
    );

    let changed = setup.folder.path().join("changed");
    testing::mod_folder(&changed, "ann.skins", "1.0.0", "");
    fs::write(changed.join("README.md"), "changed").unwrap();
    let package = setup.folder.path().join("changed.patchbay");
    testing::pack(&changed, &package).unwrap();
    let problems = setup
        .publisher
        .publish(&package, release(), task)
        .unwrap_err();
    assert_eq!(problems[0].code.id, "PB5109");
}

#[test]
fn games_and_advisories() {
    let setup = Setup::new();
    let task = Task::quiet();
    let publisher = Publisher::open(&setup.root()).unwrap();
    publisher
        .add_game("abc", "27382270", "1.0.3", b"index")
        .unwrap();
    let broken = Compatibility::Broken {
        reason: "`Band` is gone".into(),
    };
    let version = Version::new(1, 0, 0);
    publisher
        .set_compatibility("abc", &id("ann.skins"), &version, broken.clone())
        .unwrap();
    assert_eq!(
        code(publisher.set_compatibility("x", &id("ann.skins"), &version, broken.clone())),
        "PB5109"
    );
    for (versions, severity) in [("<1.1", Danger::Moderate), ("=1.0.0", Danger::Critical)] {
        let advisory = Advisory {
            id: id("ann.skins"),
            versions: versions.parse().unwrap(),
            reason: format!("{severity:?}"),
            severity,
            published: start(),
        };
        publisher.revoke(advisory).unwrap();
    }
    setup.sign();

    let catalog = setup.client().refresh(start(), task).unwrap();
    assert_eq!(catalog.index("abc", task).unwrap().unwrap(), b"index");
    assert_eq!(catalog.index("def", task).unwrap(), None);
    let versions = catalog
        .versions(&id("ann.skins"), task)
        .unwrap()
        .unwrap()
        .versions;
    let games = catalog.games(task).unwrap();
    assert_eq!(games.compatibility(&versions[0], "abc"), Some(&broken));
    assert_eq!(games.compatibility(&versions[1], "abc"), None);
    let advisories = catalog.advisories(task).unwrap();
    assert_eq!(
        advisories
            .find(&id("ann.skins"), &version)
            .unwrap()
            .severity,
        Danger::Critical
    );
    assert!(
        advisories
            .find(&id("ann.skins"), &Version::new(1, 1, 0))
            .is_none()
    );
}

#[test]
fn a_damaged_cache_repairs_itself() {
    let setup = Setup::new();
    let task = Task::quiet();
    let client = setup.client();
    client.refresh(start(), task).unwrap().mods(task).unwrap();
    for entry in fs::read_dir(setup.folder.path().join("client/content")).unwrap() {
        fs::write(entry.unwrap().path(), "garbage").unwrap();
    }
    assert_eq!(client.cached(start()).unwrap().mods(task).unwrap().len(), 2);
}

#[test]
fn times_are_written_like_in_the_documentation() {
    assert_eq!(start().to_string(), "2026-12-21T12:00:00Z");
    assert_eq!(
        serde_json::to_string(&start()).unwrap(),
        "\"2026-12-21T12:00:00Z\""
    );
    assert!("yesterday".parse::<Timestamp>().is_err());
}

/// A web server for one folder, with ETags. Returns its address and the list of requests.
fn serve(folder: PathBuf) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1/", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = requests.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (folder, log) = (folder.clone(), log.clone());
            std::thread::spawn(move || answer(stream, &folder, &log));
        }
    });
    (address, requests)
}

fn answer(mut stream: TcpStream, folder: &Path, log: &Mutex<Vec<String>>) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().unwrap()?;
    let path = request
        .split(' ')
        .nth(1)
        .unwrap()
        .trim_start_matches("/v1/")
        .to_owned();
    let mut known = None;
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(": ")
            && name.eq_ignore_ascii_case("if-none-match")
        {
            known = Some(value.to_owned());
        }
    }
    let content = fs::read(folder.join(&path));
    let etag = content
        .as_ref()
        .map(|c| format!("\"{}\"", crate::files::sha256(c)))
        .ok();
    let (status, content) = match content {
        _ if path == "redirect" => ("302 Found\r\nLocation: http://127.0.0.1:1/", Vec::new()),
        _ if path == "endless" => ("200 OK", vec![b'x'; 100_000]),
        _ if path.starts_with("to/") => {
            let status = format!("302 Found\r\nLocation: {}", &path[3..]);
            write!(
                stream,
                "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
            )?;
            return Ok(());
        }
        Err(_) => ("404 Not Found", Vec::new()),
        Ok(_) if etag == known => ("304 Not Modified", Vec::new()),
        Ok(content) => ("200 OK", content),
    };
    log.lock().unwrap().push(format!("{path} {}", &status[..3]));
    write!(
        stream,
        "HTTP/1.1 {status}\r\nConnection: close\r\nETag: {}\r\n",
        etag.unwrap_or_default()
    )?;
    if path != "endless" {
        write!(stream, "Content-Length: {}\r\n", content.len())?;
    }
    stream.write_all(b"\r\n")?;
    stream.write_all(&content)?;
    Ok(())
}

/// Some computers reset local connections at random; a program with nothing but a listener and a
/// loop sees it as well. Only those errors are hidden here.
struct Local(HttpSource);

impl Source for Local {
    fn get(&self, fetch: &Fetch, out: &mut dyn Write, task: Task) -> Result<Reply, Diagnostic> {
        for _ in 0..50 {
            let mut received = Vec::new();
            let result = self.0.get(fetch, &mut received, task);
            let is_reset = |text: &str| text.contains("10054") || text.contains("10053");
            if !matches!(&result, Err(problem) if is_reset(&problem.message)) {
                out.write_all(&received).unwrap();
                return result;
            }
        }
        panic!("every connection was reset");
    }
}

/// Fails twice before every answer.
struct Unreliable(FolderSource, std::sync::atomic::AtomicU32);

impl Source for Unreliable {
    fn get(&self, fetch: &Fetch, out: &mut dyn Write, task: Task) -> Result<Reply, Diagnostic> {
        if self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 3 < 2 {
            out.write_all(b"half of the").unwrap();
            return Err(Diagnostic::new(
                &crate::diagnostic::codes::REGISTRY_UNREACHABLE,
                "broken",
            ));
        }
        self.0.get(fetch, out, task)
    }
}

#[test]
fn broken_connections_are_tried_again() {
    let setup = Setup::new();
    let task = Task::quiet();
    let source = FolderSource::new(&setup.root()).unwrap();
    let client = setup.client_for(Box::new(Unreliable(source, 0.into())));
    let catalog = client.refresh(start(), task).unwrap();
    let entry = &catalog
        .versions(&id("ann.skins"), task)
        .unwrap()
        .unwrap()
        .versions[0];
    catalog.install(entry, &setup.cache(), task).unwrap();
}

/// Updates of Patchbay come from GitHub, which sends every download on to another host.
#[test]
fn a_source_can_be_kept_to_some_hosts_also_on_the_way() {
    let setup = Setup::new();
    let (address, requests) = serve(setup.root());
    let is_allowed = |host: &str| host == "127.0.0.1";
    let get = |location: &str| {
        let source = Local(HttpSource::only(&address, is_allowed).unwrap());
        let fetch = Fetch {
            location,
            etag: None,
            limit: 1 << 20,
            what: "",
        };
        let mut content = Vec::new();
        let result = source.get(&fetch, &mut content, Task::quiet());
        result.map(|_| content).map_err(|problem| problem.message)
    };
    let expected = fs::read(setup.root().join("mods.json")).unwrap();
    assert_eq!(get("mods.json").unwrap(), expected);
    let sent_on = format!("{address}to/{address}mods.json");
    assert_eq!(get(&sent_on).unwrap(), expected);

    let elsewhere = address.replace("127.0.0.1", "localhost");
    let before = requests.lock().unwrap().len();
    for next in [&format!("{elsewhere}mods.json"), "https://evil.example/x"] {
        let problem = get(&format!("{address}to/{next}")).unwrap_err();
        assert!(
            problem.contains(&format!("it leads to {next}")),
            "{problem}"
        );
    }
    assert!(
        get("https://evil.example/x")
            .unwrap_err()
            .contains("leads to")
    );
    assert_eq!(requests.lock().unwrap().len(), before, "nobody was asked");
    let round = format!(
        "{address}{}{address}mods.json",
        format!("to/{address}").repeat(6)
    );
    assert!(
        get(&round)
            .unwrap_err()
            .contains("from one address to the next")
    );
}

#[test]
fn http_with_etags() {
    let setup = Setup::new();
    let task = Task::quiet();
    let (address, requests) = serve(setup.root());
    let seen = || {
        let mut seen = std::mem::take(&mut *requests.lock().unwrap());
        // The client repeats a request if the connection breaks.
        seen.dedup();
        seen
    };
    let client = setup.client_for(Box::new(Local(HttpSource::new(&address).unwrap())));

    let catalog = client.refresh(start(), task).unwrap();
    let all = [
        "root.json 200",
        "root.json.sig 200",
        "mods.json 200",
        "games.json 200",
        "advisories.json 200",
    ];
    assert_eq!(seen(), all);
    client.refresh(start(), task).unwrap().mods(task).unwrap();
    assert_eq!(
        seen(),
        ["root.json 304"],
        "nothing changed, nothing is loaded again"
    );

    let entry = catalog
        .versions(&id("ann.skins"), task)
        .unwrap()
        .unwrap()
        .versions[0]
        .clone();
    catalog.install(&entry, &setup.cache(), task).unwrap();
    seen();

    setup.publish("ann.skins", "1.2.0", "");
    setup.sign();
    let catalog = client.refresh(start(), task).unwrap();
    assert_eq!(catalog.mods(task).unwrap()[0].latest, Version::new(1, 2, 0));
    assert_eq!(seen(), all[..3], "only the list of mods is different");
}

#[test]
fn http_limits_and_errors() {
    let setup = Setup::new();
    let (address, _) = serve(setup.root());
    let source = Local(HttpSource::new(&address).unwrap());
    let get = |location: &str| {
        let fetch = Fetch {
            location,
            etag: None,
            limit: 1000,
            what: "",
        };
        let mut out = Vec::new();
        (code(source.get(&fetch, &mut out, Task::quiet())), out.len())
    };
    assert_eq!(get("missing"), ("PB5101", 0));
    assert_eq!(
        get("redirect").0,
        "PB5101",
        "a local server cannot send us elsewhere"
    );
    let (code, received) = get("endless");
    assert_eq!(code, "PB5107");
    assert!(received < 300_000, "the download stops at the limit");
    assert_eq!(get("bob.highway.json/../x").0, "PB5108");
}
