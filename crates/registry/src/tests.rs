//! Whole registries of mods without code, so that no game is needed. Mods with code are tried by the
//! end-to-end test of `patchbay-cli`.

use super::*;
use crate::build::build_within;
use crate::repository::Allowance;
use patchbay_check::Platform;
use patchbay_core::package::PackageSource;
use patchbay_core::registry::{Advisory, AdvisoryList, Danger, Timestamp, Trust};
use patchbay_core::{Home, Task, files};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tempfile::TempDir;

const MONTH: Duration = Duration::from_secs(30 * 24 * 60 * 60);

struct World {
    folder: TempDir,
    repository: Repository,
    examiner: Examiner,
}

fn quiet() -> Task<'static> {
    Task::quiet()
}

fn now() -> Timestamp {
    Timestamp::now()
}

impl World {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let base = folder.path().join("base");
        Repository::create(&base, "Test", "ann").unwrap();
        let repository = Repository::open(&base, &folder.path().join("downloads")).unwrap();
        let platform = Platform::new(Vec::new(), []).unwrap();
        Self {
            folder,
            repository,
            examiner: Examiner::without_games(platform),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn package(&self, id: &str, version: &str) -> PathBuf {
        package(self.folder.path(), id, version, "")
    }

    /// With a line for `authors.toml`.
    fn with_author(line: &str) -> Self {
        let world = Self::new();
        append(&world.repository, "authors.toml", line);
        world
    }

    /// Reads `registry.toml` again after a maintainer was added.
    fn add_maintainer(&mut self, line: &str) {
        append(&self.repository, "registry.toml", line);
        self.repository =
            Repository::open(self.repository.folder(), &self.path("downloads")).unwrap();
    }

    fn build(&self) -> Result<Built, Vec<Diagnostic>> {
        build(
            &self.repository,
            &self.examiner,
            &self.path("site"),
            now(),
            quiet(),
        )
    }

    /// A copy of the repository for a pull request, changed by `change`.
    fn propose(
        &self,
        (name, id): (&str, u64),
        change: impl FnOnce(&Repository),
    ) -> Result<Review, String> {
        let folder = self.path("proposed");
        if folder.exists() {
            fs::remove_dir_all(&folder).unwrap();
        }
        copy(self.repository.folder(), &folder);
        let proposed = Repository::open(&folder, &self.path("downloads")).unwrap();
        change(&proposed);
        let submitter = Submitter {
            name: name.to_owned(),
            id,
        };
        review(
            &self.repository,
            &proposed,
            &submitter,
            &self.examiner,
            now(),
            quiet(),
        )
        .map_err(|problems| problems.iter().map(|p| format!("{p:?}\n")).collect())
    }
}

/// `more` goes to the end of `patchbay.toml`.
fn package(folder: &Path, id: &str, version: &str, more: &str) -> PathBuf {
    let source = folder.join(format!("{id}-{version}"));
    fs::create_dir_all(&source).unwrap();
    let toml = format!(
        "[mod]\nid = \"{id}\"\nname = \"Test\"\nversion = \"{version}\"\ndescription = \"A test\"\n\
         authors = [\"Tester\"]\nside = \"client\"\nicon = \"icon.png\"\nreadme = \"README.md\"\n\n\
         [game]\npatchbay = \">=0.1, <0.2\"\n{more}"
    );
    fs::write(source.join("patchbay.toml"), toml).unwrap();
    fs::write(source.join("README.md"), format!("# {id} {version}")).unwrap();
    fs::write(
        source.join("icon.png"),
        include_bytes!("../../../sdk/templates/mod/icon.png"),
    )
    .unwrap();
    let output = folder.join(format!("{id}-{version}.patchbay"));
    PackageSource::from_folder(&source)
        .unwrap()
        .write(&output, quiet())
        .unwrap();
    output
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().map(Result::unwrap) {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn append(repository: &Repository, file: &str, line: &str) {
    let path = repository.folder().join(file);
    let text = fs::read_to_string(&path).unwrap();
    fs::write(path, format!("{text}{line}\n")).unwrap();
}

/// A server of an author. Pauses after every byte.
fn serve(content: Vec<u8>, pause: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/mod.patchbay", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let content = content.clone();
            std::thread::spawn(move || {
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    if stream.read_exact(&mut byte).is_err() {
                        return;
                    }
                    request.extend(byte);
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n",
                    content.len()
                );
                let _ = write!(stream, "Connection: close\r\n\r\n");
                for part in content.chunks(if pause.is_zero() { 4096 } else { 1 }) {
                    if stream.write_all(part).is_err() {
                        break;
                    }
                    std::thread::sleep(pause);
                }
            });
        }
    });
    url
}

/// An address at which nobody answers.
const DEAD: &str = "http://127.0.0.1:1/mod.patchbay";

fn messages(problems: &[Diagnostic]) -> String {
    problems
        .iter()
        .map(|p| format!("{} {:?}\n", p.message, p.notes))
        .collect()
}

#[test]
fn a_registry_can_be_built_signed_and_read_back() {
    let world = World::new();
    let repository = &world.repository;
    for version in ["1.0.0", "1.1.0"] {
        repository
            .add(&world.package("zoe.glow", version), None, now(), quiet())
            .unwrap();
    }
    let read = repository
        .add(&world.package("ann.skins", "0.1.0"), None, now(), quiet())
        .unwrap();
    append(repository, "reviewed.toml", "");
    let reviewed = format!("sha256 = [\"{}\"]", read.submission.sha256);
    fs::write(repository.folder().join("reviewed.toml"), reviewed).unwrap();
    repository
        .yank(
            &"zoe.glow".parse().unwrap(),
            &"1.1.0".parse().unwrap(),
            true,
        )
        .unwrap();

    let built = world.build().unwrap();
    assert_eq!((built.versions, built.remarks.len()), (3, 0));
    let key_file = world.path("secret.key");
    let public = create_key(&key_file).unwrap();
    let location = built.folder.to_str().unwrap().to_owned();
    assert!(
        verify(&location, public.clone(), now(), quiet()).is_err(),
        "it is not signed yet"
    );

    let key = read_key(&key_file).unwrap();
    let first = sign(&built.folder, &key, now(), 30).unwrap();
    let verified = verify(&location, public.clone(), now(), quiet()).unwrap();
    assert_eq!(
        (verified.name.as_str(), verified.mods, verified.versions),
        ("Test", 2, 3)
    );

    let home = Home::new(world.path("home")).unwrap();
    let source = patchbay_core::registry::open_source(&location).unwrap();
    let client = patchbay_core::registry::Client::new(
        source,
        vec![public.clone()],
        home.registry(&location),
    );
    let mods = client
        .refresh(now(), quiet())
        .unwrap()
        .mods(quiet())
        .unwrap();
    let found: Vec<_> = mods
        .iter()
        .map(|m| (m.id.as_str(), m.latest.to_string(), m.trust))
        .collect();
    let expected = [
        ("ann.skins", "0.1.0".to_owned(), Trust::Reviewed),
        ("zoe.glow", "1.0.0".to_owned(), Trust::Checked),
    ];
    assert_eq!(found, expected, "1.1.0 is withdrawn");

    // The website is built from nothing each time, but clients must not take it for an old one.
    let again = world.build().unwrap();
    let second = sign(&again.folder, &key, now().plus(Duration::from_secs(60)), 30).unwrap();
    assert!(second.serial > first.serial);
    client.refresh(now(), quiet()).unwrap();

    let other = create_key(&world.path("other.key")).unwrap();
    assert!(verify(&location, other, now(), quiet()).is_err());
    assert!(
        verify(&location, public, now().plus(MONTH + MONTH), quiet()).is_err(),
        "expired"
    );
}

#[test]
fn damaged_files_are_found() {
    let world = World::new();
    world
        .repository
        .add(&world.package("zoe.glow", "1.0.0"), None, now(), quiet())
        .unwrap();
    let built = world.build().unwrap();
    let public = create_key(&world.path("k.key")).unwrap();
    sign(
        &built.folder,
        &read_key(&world.path("k.key")).unwrap(),
        now(),
        30,
    )
    .unwrap();
    let file = fs::read_dir(built.folder.join("files"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut content = fs::read(&file).unwrap();
    content[100] ^= 1;
    fs::write(&file, content).unwrap();
    let problems = verify(built.folder.to_str().unwrap(), public, now(), quiet()).unwrap_err();
    assert_eq!(problems[0].code.id, "PB5105");
}

#[test]
fn a_changed_package_or_a_wrong_path_is_left_out() {
    let world = World::new();
    let repository = &world.repository;
    repository
        .add(&world.package("ann.skins", "1.0.0"), None, now(), quiet())
        .unwrap();
    let glow = repository
        .add(&world.package("zoe.glow", "1.0.0"), None, now(), quiet())
        .unwrap();
    let mods = repository.folder().join("mods/zoe.glow");
    fs::copy(mods.join("1.0.0.toml"), mods.join("9.0.0.toml")).unwrap();
    let built = world.build().unwrap();
    let left_out = messages(&built.left_out);
    assert!(
        left_out.contains("leads to a package of zoe.glow 1.0.0"),
        "{left_out}"
    );
    assert!(
        left_out.contains("so zoe.glow 9.0.0 is left out"),
        "{left_out}"
    );
    assert_eq!(
        (built.versions, built.left_out.len(), built.remarks.len()),
        (2, 1, 0)
    );
    fs::remove_file(mods.join("9.0.0.toml")).unwrap();

    let hosted = format!("packages/{}.patchbay", glow.submission.sha256);
    fs::write(repository.folder().join(hosted), "something else").unwrap();
    let built = world.build().unwrap();
    assert_eq!((built.versions, built.left_out[0].code.id), (1, "PB5105"));
    // Once it is withdrawn, nobody has to look after it any more.
    repository
        .yank(
            &"zoe.glow".parse().unwrap(),
            &"1.0.0".parse().unwrap(),
            true,
        )
        .unwrap();
    let built = world.build().unwrap();
    assert_eq!(
        (built.versions, built.left_out.len(), built.remarks.len()),
        (1, 0, 1)
    );
    assert!(!built.remarks[0].is_error());
}

#[test]
fn one_author_cannot_stop_the_others() {
    let world = World::new();
    let repository = &world.repository;
    repository
        .add(&world.package("ann.skins", "1.0.0"), None, now(), quiet())
        .unwrap();
    let linked = world.package("bob.linked", "1.0.0");
    let url = serve(fs::read(&linked).unwrap(), Duration::ZERO);
    repository
        .add(&linked, Some(url.clone()), now(), quiet())
        .unwrap();

    let add = |version: &str, url: &str, age: u64| {
        let published = now().plus(Duration::from_secs(1000 - age));
        let package = world.package("zoe.glow", version);
        repository
            .add(&package, Some(url.to_owned()), published, quiet())
            .unwrap();
    };
    // Every byte takes a while, so that it would take hours, but the connection is never silent.
    let slow = serve(vec![0; 100_000], Duration::from_millis(100));
    add("1.3.0", DEAD, 0);
    add("1.2.0", &slow, 1);
    add("1.1.0", &url, 2);
    add("1.0.0", DEAD, 3);
    add("0.9.0", DEAD, 4);
    repository
        .yank(
            &"zoe.glow".parse().unwrap(),
            &"1.0.0".parse().unwrap(),
            true,
        )
        .unwrap();
    let advisory = Advisory {
        id: "zoe.glow".parse().unwrap(),
        versions: "<1".parse().unwrap(),
        reason: "It deletes settings".to_owned(),
        severity: Danger::High,
        published: now(),
    };
    repository.add_advisory(&advisory).unwrap();

    let allowance = Allowance {
        time: Duration::from_secs(3),
        bytes: 1 << 20,
    };
    let built = build_within(
        allowance,
        repository,
        &world.examiner,
        &world.path("site"),
        now(),
        quiet(),
    )
    .unwrap();
    assert_eq!(built.versions, 2, "{built:?}");
    assert!(built.folder.join("mods/bob.linked.json").is_file());
    let list = fs::read_to_string(built.folder.join("advisories.json")).unwrap();
    assert!(list.contains("It deletes settings"));
    let left_out = messages(&built.left_out);
    for version in ["1.3.0", "1.2.0", "1.1.0"] {
        assert!(
            left_out.contains(&format!("so zoe.glow {version} is left out")),
            "{left_out}"
        );
    }
    assert!(
        left_out.contains("the author's other packages took too long"),
        "{left_out}"
    );
    assert_eq!(built.left_out.len(), 3);
    let remarks = messages(&built.remarks);
    for version in ["1.0.0", "0.9.0"] {
        let expected = format!("zoe.glow {version} is withdrawn and not listed any more");
        assert!(remarks.contains(&expected), "{remarks}");
    }
}

#[test]
fn a_mod_needs_the_mods_it_builds_on() {
    let world = World::with_author("zoe = { zoe = 7 }");
    let needs = "\n[dependencies]\n\"ann.library\" = \">=1.0\"\n";
    let glow = package(world.folder.path(), "zoe.glow", "1.0.0", needs);
    let add = |repository: &Repository| {
        repository.add(&glow, None, now(), quiet()).unwrap();
    };
    let refused = world.propose(("zoe", 7), add).unwrap_err();
    assert!(
        refused.contains("needs ann.library >=1.0, which the registry lacks"),
        "{refused}"
    );
    let old = world.package("ann.library", "0.9.0");
    world.repository.add(&old, None, now(), quiet()).unwrap();
    assert!(world.propose(("zoe", 7), add).is_err(), "too old");
    let new = world.package("ann.library", "1.1.0");
    world.repository.add(&new, None, now(), quiet()).unwrap();
    world.propose(("zoe", 7), add).unwrap();

    add(&world.repository);
    assert_eq!(world.build().unwrap().versions, 3);
    let (id, version) = ("ann.library".parse().unwrap(), "1.1.0".parse().unwrap());
    world.repository.yank(&id, &version, true).unwrap();
    let built = world.build().unwrap();
    assert!(messages(&built.left_out).contains("so zoe.glow 1.0.0 is left out"));
}

#[test]
fn advisories_reach_the_website() {
    let world = World::new();
    let advisory = Advisory {
        id: "zoe.glow".parse().unwrap(),
        versions: "<2".parse().unwrap(),
        reason: "It deletes \"settings\"".to_owned(),
        severity: Danger::High,
        published: now(),
    };
    let first = world.repository.add_advisory(&advisory).unwrap();
    assert_ne!(first, world.repository.add_advisory(&advisory).unwrap());
    let built = world.build().unwrap();
    let text = fs::read_to_string(built.folder.join("advisories.json")).unwrap();
    let list: AdvisoryList = serde_json::from_str(&text).unwrap();
    assert_eq!(list.advisories, [advisory.clone(), advisory]);
}
#[test]
fn a_key_is_never_overwritten() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("my.key");
    let public = create_key(&path).unwrap();
    assert!(create_key(&path).is_err());
    assert_eq!(read_key(&path).unwrap().public(), public);
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("Never put it into a Git repository"));
    // Also as people paste it into a secret, with Windows line ends.
    assert_eq!(
        parse_key(&text.replace('\n', "\r\n")).unwrap().public(),
        public
    );
    assert!(parse_key("# nothing").is_err());
}

#[test]
fn authors_submit_their_own_mods_and_nothing_else() {
    let world = World::with_author("zoe = { Zoe-On-GitHub = 7 }");
    let base = &world.repository;
    base.add(&world.package("zoe.glow", "1.0.0"), None, now(), quiet())
        .unwrap();
    let new = world.package("zoe.glow", "1.1.0");
    let add = |repository: &Repository| {
        repository.add(&new, None, now(), quiet()).unwrap();
    };

    let review = world.propose(("zoe-on-github", 7), add).unwrap();
    let expected = "(zoe.glow) 1.1.0, a client mod by Tester: \"A test\"";
    assert!(
        review.summary.iter().any(|line| line.contains(expected)),
        "{review:?}"
    );
    let refused = world.propose(("mallory", 13), add).unwrap_err();
    assert!(
        refused.contains("mallory may not submit zoe.glow"),
        "{refused}"
    );
    // The number decides: she renamed her account, and somebody else took the old name.
    world.propose(("zoe-is-new", 7), add).unwrap();
    assert!(world.propose(("Zoe-On-GitHub", 13), add).is_err());

    // Making oneself an owner of somebody else's name is shown to the maintainers, and a second name
    // cannot be taken along.
    let steal = |repository: &Repository| {
        let path = repository.folder().join("authors.toml");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(path, text.replace("GitHub = 7", "GitHub = 7, mallory = 13")).unwrap();
    };
    let review = world.propose(("mallory", 13), steal).unwrap();
    assert!(review.summary[0].contains("a maintainer has to approve"));
    let steal_and_add = |repository: &Repository| {
        steal(repository);
        add(repository);
    };
    let problems = world.propose(("mallory", 13), steal_and_add).unwrap_err();
    assert!(problems.contains("mallory may not submit zoe.glow"));
    for line in [
        "mal = { mallory = 13, friend = 14 }",
        "mal = { zoe = 13 }",
        "mal = { mallory = 7 }",
    ] {
        let wrong = |repository: &Repository| append(repository, "authors.toml", line);
        let refused = world.propose(("mallory", 13), wrong).unwrap_err();
        assert!(
            refused.contains("write `mal = { mallory = 13 }`"),
            "{refused}"
        );
    }

    let newcomer = world.package("bob.first", "0.1.0");
    let first = |repository: &Repository| {
        append(repository, "authors.toml", "bob = { bob = 8 }");
        repository.add(&newcomer, None, now(), quiet()).unwrap();
    };
    let review = world.propose(("bob", 8), first).unwrap();
    assert_eq!(review.summary[0], "bob becomes the author `bob`.");
}

#[test]
fn a_name_with_mods_is_never_free() {
    let mut world = World::new();
    world
        .repository
        .add(&world.package("zoe.glow", "1.0.0"), None, now(), quiet())
        .unwrap();
    let new = world.package("zoe.glow", "1.0.1");
    let claim = |repository: &Repository| {
        append(repository, "authors.toml", "zoe = { mallory = 13 }");
        repository.add(&new, None, now(), quiet()).unwrap();
    };
    let refused = world.propose(("mallory", 13), claim).unwrap_err();
    assert!(
        refused.contains("the registry has mods of `zoe` already"),
        "{refused}"
    );
    // Her account comes back.
    world.add_maintainer("ann = 1");
    let give = |repository: &Repository| append(repository, "authors.toml", "zoe = { zoe = 7 }");
    let review = world.propose(("ann", 1), give).unwrap();
    assert_eq!(review.summary, ["Mods of `zoe` may be submitted by zoe."]);
}

#[test]
fn maintainers_can_act_for_others() {
    let mut world = World::with_author("zoe = { zoe = 7 }");
    world
        .repository
        .add(&world.package("zoe.glow", "1.0.0"), None, now(), quiet())
        .unwrap();
    let (id, version) = ("zoe.glow".parse().unwrap(), "1.0.0".parse().unwrap());
    let file = "mods/zoe.glow/1.0.0.toml";
    let yank = |r: &Repository| r.yank(&id, &version, true).unwrap();
    let delete = |r: &Repository| fs::remove_file(r.folder().join(file)).unwrap();
    let block = |r: &Repository| {
        let path = r.folder().join("authors.toml");
        let text = fs::read_to_string(&path).unwrap();
        fs::write(path, text.replace("{ zoe = 7 }", "{}")).unwrap();
    };
    let promote = |r: &Repository| {
        append(r, "registry.toml", "mallory = 13");
        yank(r);
    };
    assert!(
        world.propose(("ann", 1), yank).is_err(),
        "not a maintainer yet"
    );
    world.add_maintainer("ann = 1");
    assert!(
        world.propose(("mallory", 13), promote).is_err(),
        "nobody makes himself one"
    );
    let review = world.propose(("ann", 1), yank).unwrap();
    assert_eq!(review.summary, ["zoe.glow 1.0.0 is withdrawn."]);
    let review = world.propose(("ann", 1), delete).unwrap();
    assert_eq!(review.summary, ["zoe.glow 1.0.0 is deleted."]);
    let review = world.propose(("ann", 1), block).unwrap();
    assert_eq!(review.summary, ["Nobody may submit mods of `zoe`."]);
    // What is published stays what it is, for them too, and their packages are checked.
    let change = |r: &Repository| {
        let path = r.folder().join(file);
        let text = fs::read_to_string(&path).unwrap();
        fs::write(path, text.replace("sha256 = \"", "sha256 = \"0")).unwrap();
    };
    assert!(
        world
            .propose(("ann", 1), change)
            .unwrap_err()
            .contains("must not change")
    );
    let new = world.package("zoe.glow", "1.1.0");
    let add_wrong = |r: &Repository| {
        r.add(&new, None, now(), quiet()).unwrap();
        fs::remove_dir_all(r.folder().join("packages")).unwrap();
    };
    assert!(world.propose(("ann", 1), add_wrong).is_err());
}

#[test]
fn files_in_a_pull_request_do_not_replace_the_download() {
    let world = World::with_author("zoe = { zoe = 7 }");
    let package = world.package("zoe.glow", "1.0.0");
    let submit = |url: &str| {
        world.propose(("zoe", 7), |r| {
            let added = r
                .add(&package, Some(url.to_owned()), now(), quiet())
                .unwrap();
            let folder = r.folder().join(".cache");
            fs::create_dir_all(&folder).unwrap();
            let name = format!("{}.patchbay", added.submission.sha256);
            fs::copy(&package, folder.join(name)).unwrap();
        })
    };
    let refused = submit("https://127.0.0.1:1/mod.patchbay").unwrap_err();
    assert!(
        refused.contains("cannot download https://127.0.0.1:1"),
        "{refused}"
    );
    // Not even a file that was downloaded before makes up for an address nobody can use.
    let sha256 = files::sha256(&fs::read(&package).unwrap());
    fs::create_dir_all(world.path("downloads")).unwrap();
    fs::copy(
        &package,
        world.path("downloads").join(format!("{sha256}.patchbay")),
    )
    .unwrap();
    for wrong in [
        "",
        "https://a b/",
        "http://localhost:1/mod.patchbay",
        "file:///C:/mod.patchbay",
    ] {
        assert!(submit(wrong).is_err(), "{wrong}");
    }
    let review = submit("https://mods.example/mod.patchbay").unwrap();
    assert!(
        review.summary.iter().any(|line| line.contains(".cache/")),
        "{review:?}"
    );
}

#[test]
fn another_spelling_does_not_avoid_the_rules() {
    let world = World::with_author("zoe = { zoe = 7 }");
    world
        .repository
        .add(&world.package("zoe.glow", "1.0.0"), None, now(), quiet())
        .unwrap();
    for (name, wrong) in [("mods", "MODS"), ("authors.toml", "Authors.toml")] {
        let refused = world.propose(("mallory", 13), |r| {
            fs::rename(r.folder().join(name), r.folder().join(wrong)).unwrap();
            let problem = r.submissions().unwrap_err();
            assert!(problem.message.contains("has to be written"), "{problem:?}");
        });
        assert!(
            refused
                .unwrap_err()
                .contains(&format!("has to be written `{name}`"))
        );
    }
}

#[test]
fn borrowed_names_are_shown() {
    let world = World::with_author("tester = { someone = 1 }\nmal = { mallory = 13 }");
    let new = world.package("mal.glow", "1.0.0");
    let add = |r: &Repository| drop(r.add(&new, None, now(), quiet()).unwrap());
    let review = world.propose(("mallory", 13), add).unwrap();
    let warning = review
        .summary
        .iter()
        .find(|line| line.starts_with("ATTENTION"));
    assert!(warning.unwrap().contains("\"Tester\""), "{review:?}");
    // The same person under a second name is nothing special.
    let world = World::with_author("tester = { someone = 13 }\nmal = { mallory = 13 }");
    let review = world.propose(("mallory", 13), add).unwrap();
    assert!(
        !review
            .summary
            .iter()
            .any(|line| line.starts_with("ATTENTION")),
        "{review:?}"
    );
}

impl World {
    fn inspect(&self, (name, id): (&str, u64), file: &Path) -> Inspection {
        let submitter = Submitter {
            name: name.to_owned(),
            id,
        };
        inspect(&self.repository, &submitter, &self.examiner, file, quiet()).unwrap()
    }
}

fn problems(inspection: &Inspection) -> String {
    let lines = inspection
        .problems
        .iter()
        .map(|p| format!("{} {} {:?}\n", p.code, p.message, p.help));
    lines.collect()
}

#[test]
fn an_upload_is_shown_before_it_is_published() {
    let world = World::with_author("zoe = { zoe = 7 }");
    let file = world.package("zoe.glow", "1.0.0");
    let found = world.inspect(("zoe", 7), &file);
    assert_eq!(found.verdict, Verdict::Passed, "{}", problems(&found));
    assert!(!found.new_author && found.attention.is_empty(), "{found:?}");
    let shown = found.shown.as_ref().unwrap();
    assert_eq!((&*shown.id, &*shown.version), ("zoe.glow", "1.0.0"));
    assert_eq!(shown.readme, "# zoe.glow 1.0.0");
    assert!(shown.icon.starts_with("iVBORw0KGgo"));
    assert_eq!(found.sha256, files::sha256(&fs::read(&file).unwrap()));

    let json = serde_json::to_value(&found).unwrap();
    assert_eq!(json["format"], 1);
    assert_eq!(json["verdict"], "passed");
    assert_eq!(json["mod"]["side"], "client");

    // Nobody has the name yet, so it becomes that of the account.
    let found = world.inspect(("bob", 8), &world.package("bob.first", "0.1.0"));
    assert_eq!(found.verdict, Verdict::Passed);
    assert!(found.new_author);
}

#[test]
fn an_upload_that_breaks_a_rule_can_be_corrected() {
    let world = World::with_author("zoe = { zoe = 7 }");
    let file = world.package("zoe.glow", "1.0.0");
    for who in [("mallory", 13), ("zoe", 13)] {
        let found = world.inspect(who, &file);
        assert_eq!(found.verdict, Verdict::NeedsFix);
        assert!(problems(&found).contains("belong to somebody else"));
    }

    world.repository.add(&file, None, now(), quiet()).unwrap();
    let found = world.inspect(("zoe", 7), &file);
    assert_eq!(found.verdict, Verdict::NeedsFix);
    assert!(problems(&found).contains("raise the version number"));

    let needs = "\n[dependencies]\n\"bob.lib\" = \"^1\"\n";
    let file = package(world.folder.path(), "zoe.show", "1.0.0", needs);
    let found = world.inspect(("zoe", 7), &file);
    assert_eq!(found.verdict, Verdict::NeedsFix);
    assert!(problems(&found).contains("submit that mod first"));
    assert!(found.shown.is_some());

    let nonsense = world.path("holiday.patchbay");
    fs::write(&nonsense, "not a mod, but long enough to be read").unwrap();
    let found = world.inspect(("zoe", 7), &nonsense);
    assert_eq!(found.verdict, Verdict::NeedsFix);
    assert!(found.shown.is_none());
    let text = problems(&found);
    let folder = world.folder.path().display().to_string();
    assert!(text.contains("the file is not a usable package") && !text.contains(&folder));
}

#[test]
fn harmful_uploads_are_recognized() {
    let world = World::with_author("zoe = { zoe = 7 }");
    let file = world.package("zoe.glow", "1.0.0");
    world.repository.add(&file, None, now(), quiet()).unwrap();

    // The same archive with a path that leads out of it. Names are not compressed.
    let mut content = fs::read(&file).unwrap();
    let (name, other) = (b"README.md", b"../../r.m");
    let places: Vec<_> = content
        .windows(name.len())
        .enumerate()
        .filter(|(_, part)| part == name)
        .map(|(at, _)| at)
        .collect();
    assert!(places.len() >= 2);
    for at in places {
        content[at..at + name.len()].copy_from_slice(other);
    }
    let climbing = world.path("climbing.patchbay");
    fs::write(&climbing, content).unwrap();
    let found = world.inspect(("mallory", 13), &climbing);
    assert_eq!(found.verdict, Verdict::Malicious);
    assert!(problems(&found).contains("tries to write outside of its folder"));

    // One that was found out later cannot come back, whoever sends it.
    let mut advisory = Advisory {
        id: "zoe.glow".parse().unwrap(),
        versions: "<1.1".parse().unwrap(),
        reason: "It loses scores".to_owned(),
        severity: Danger::High,
        published: now(),
    };
    world.repository.add_advisory(&advisory).unwrap();
    let found = world.inspect(("zoe", 7), &file);
    assert_eq!(found.verdict, Verdict::NeedsFix, "a mistake is no crime");
    assert!(problems(&found).contains("It loses scores"));
    advisory.severity = Danger::Critical;
    world.repository.add_advisory(&advisory).unwrap();
    let found = world.inspect(("mallory", 13), &file);
    assert_eq!(found.verdict, Verdict::Malicious);
}

#[test]
fn maintainers_hear_about_names_that_mislead() {
    let world = World::with_author("zoe = { zoe = 7 }\ntester = { someone = 1 }");
    let file = world.package("zoe.glow", "1.0.0");
    world.repository.add(&file, None, now(), quiet()).unwrap();
    let attention = |who, id| {
        let found = world.inspect(who, &world.package(id, "1.0.0"));
        assert_eq!(found.verdict, Verdict::Passed, "{}", problems(&found));
        found.attention.join("\n")
    };
    let text = attention(("mallory", 13), "mal.glow");
    assert!(text.contains("There is already a mod with this name: zoe.glow."));
    assert!(text.contains("\"Tester\""), "{text}");
    assert!(attention(("mallory", 13), "patchbay_team.hello").contains("sounds official"));
    assert!(attention(("zoe", 7), "zoe_two.hello").contains("takes a second name"));
}

#[test]
fn published_versions_do_not_change() {
    let world = World::with_author("zoe = { zoe = 7 }");
    let zoe = ("zoe", 7);
    let base = &world.repository;
    base.add(&world.package("zoe.glow", "1.0.0"), None, now(), quiet())
        .unwrap();
    let (id, version) = ("zoe.glow".parse().unwrap(), "1.0.0".parse().unwrap());

    let review = world
        .propose(zoe, |r| r.yank(&id, &version, true).unwrap())
        .unwrap();
    assert_eq!(review.summary, ["zoe.glow 1.0.0 is withdrawn."]);

    let file = "mods/zoe.glow/1.0.0.toml";
    let deleted = world.propose(zoe, |r| fs::remove_file(r.folder().join(file)).unwrap());
    assert!(deleted.unwrap_err().contains("was deleted"));
    let changed = world.propose(zoe, |r| {
        let path = r.folder().join(file);
        let text = fs::read_to_string(&path).unwrap();
        let hash = files::sha256(b"another package");
        let old = base.submissions().unwrap()[0].submission.sha256.clone();
        fs::write(path, text.replace(&old, &hash)).unwrap();
    });
    assert!(changed.unwrap_err().contains("must not change"));
}
#[test]
fn the_server_gives_out_the_website_and_nothing_else() {
    let world = World::new();
    world
        .repository
        .add(&world.package("zoe.glow", "1.0.0"), None, now(), quiet())
        .unwrap();
    let built = world.build().unwrap();
    let public = create_key(&world.path("site/secret.key")).unwrap();
    sign(
        &built.folder,
        &read_key(&world.path("site/secret.key")).unwrap(),
        now(),
        30,
    )
    .unwrap();
    fs::write(world.path("outside.txt"), "private").unwrap();

    let server = Server::bind(world.path("site"), 0).unwrap();
    let url = server.url();
    assert!(url.starts_with("http://127.0.0.1:"));
    std::thread::spawn(move || server.run());
    let verified = verify(&url, public, now(), quiet()).unwrap();
    assert_eq!((verified.mods, verified.versions), (1, 1));

    let ask = |request: &str| {
        let address = url
            .strip_prefix("http://")
            .unwrap()
            .strip_suffix("/v1")
            .unwrap();
        // Programs that filter web traffic sit in between on some computers, and end a connection
        // now and then before everything has arrived.
        for _ in 0..20 {
            let mut stream = std::net::TcpStream::connect(address).unwrap();
            write!(stream, "{request} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            let mut answer = String::new();
            if stream.read_to_string(&mut answer).is_ok() {
                return answer;
            }
        }
        panic!("no answer to {request}");
    };
    assert!(ask("GET /v1/mods.json").starts_with("HTTP/1.1 200"));
    for path in [
        "/../outside.txt",
        "/v1/../../outside.txt",
        "/v1/..\\..\\outside.txt",
        "/v1",
        "/C:/x",
    ] {
        let answer = ask(&format!("GET {path}"));
        assert!(answer.starts_with("HTTP/1.1 404"), "{path}: {answer}");
    }
    // The key happens to lie next to the website here.
    assert!(ask("GET /secret.key").starts_with("HTTP/1.1 404"));
    assert!(ask("POST /v1/mods.json").starts_with("HTTP/1.1 405"));
}
