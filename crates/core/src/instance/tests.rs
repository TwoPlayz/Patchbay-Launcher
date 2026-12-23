use super::*;
use crate::manifest::Side;
use crate::package::EXTENSION;
use crate::registry::{
    Advisory, Catalog, Client, Compatibility, Danger, FolderSource, Publisher, Release, SecretKey,
    Timestamp,
};
use crate::task::Task;
use crate::testing;
use std::time::Duration;
use tempfile::TempDir;

/// A registry folder and a Patchbay folder next to each other.
struct World {
    folder: TempDir,
    home: Home,
    key: SecretKey,
    publisher: Publisher,
    patchbay: Version,
}

fn now() -> Timestamp {
    "2026-12-21T12:00:00Z".parse().unwrap()
}

fn id(text: &str) -> ModId {
    text.parse().unwrap()
}

fn add(text: &str) -> Change {
    Change::Add {
        id: id(text),
        version: Requirement::any(),
    }
}

fn code(problem: &Diagnostic) -> &'static str {
    problem.code.id
}

impl World {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let home = Home::new(folder.path().join("home")).unwrap();
        let publisher = Publisher::create(&folder.path().join("v1"), "Test", None, now()).unwrap();
        let key = SecretKey::generate().unwrap();
        let world = Self {
            folder,
            home,
            key,
            publisher,
            patchbay: Version::new(0, 1, 0),
        };
        world.publish("ann.skins", "1.0.0", "");
        world.publish("ann.skins", "1.1.0", "");
        world.publish(
            "bob.highway",
            "0.1.0",
            "[dependencies]\n\"ann.skins\" = \"^1\"",
        );
        world.publish("cat.lights", "2.0.0", "");
        world
    }

    fn publish(&self, id: &str, version: &str, extra: &str) {
        let package = testing::package(self.folder.path(), id, version, extra);
        let release = Release {
            trust: Trust::Checked,
            games: BTreeMap::new(),
            published: now(),
        };
        self.publisher
            .publish(&package, release, Task::quiet())
            .unwrap();
    }

    fn catalog(&self) -> Catalog {
        self.publisher
            .sign(&self.key, now(), Duration::from_secs(1000))
            .unwrap();
        self.client().refresh(now(), Task::quiet()).unwrap()
    }

    fn client(&self) -> Client {
        let source = FolderSource::new(&self.folder.path().join("v1")).unwrap();
        Client::new(
            Box::new(source),
            vec![self.key.public()],
            self.home.registry("test"),
        )
    }

    fn context<'a>(&'a self, catalog: Option<&'a Catalog>) -> Context<'a> {
        Context {
            home: &self.home,
            catalog,
            patchbay: &self.patchbay,
            build: Some("build1"),
        }
    }

    fn instances(&self) -> Instances<'_> {
        Instances::new(&self.home)
    }

    fn plan(&self, instance: &Instance, changes: &[Change]) -> Result<Planned, Vec<Diagnostic>> {
        instance.plan(changes, self.context(Some(&self.catalog())), Task::quiet())
    }

    /// Plans and applies.
    fn change(&self, instance: &Instance, changes: &[Change]) -> Instance {
        let catalog = self.catalog();
        let context = self.context(Some(&catalog));
        let planned = instance.plan(changes, context, Task::quiet()).unwrap();
        planned.apply(context, Task::quiet()).unwrap()
    }
}

/// "ann.skins 1.0.0", with `-` in front if disabled.
fn installed(instance: &Instance) -> Vec<String> {
    let text = |locked: &LockedMod| {
        let mark = if locked.enabled { "" } else { "-" };
        format!("{mark}{} {}", locked.id, locked.version)
    };
    instance.installed().iter().map(text).collect()
}

fn steps(planned: &Planned) -> Vec<String> {
    let text = |step: &Step| match &step.kind {
        StepKind::Install(version) => format!("install {} {version}", step.id),
        StepKind::Replace { from, to } => format!("replace {} {from} {to}", step.id),
        StepKind::Reinstall(version) => format!("reinstall {} {version}", step.id),
        StepKind::Remove(version) => format!("remove {} {version}", step.id),
        StepKind::Enable => format!("enable {}", step.id),
        StepKind::Disable => format!("disable {}", step.id),
    };
    planned.steps.iter().map(text).collect()
}

fn failure(result: Result<Planned, Vec<Diagnostic>>) -> Diagnostic {
    result.unwrap_err().remove(0)
}

#[test]
fn names_are_safe_as_files_and_arguments() {
    for good in ["default", "co-op_2", "a", &"x".repeat(64)] {
        check_name(good).unwrap();
    }
    for bad in [
        "",
        "Default",
        "a b",
        "../x",
        "a.b",
        "con",
        "nul",
        "patchbay-index",
        &"x".repeat(65),
    ] {
        assert_eq!(code(&check_name(bad).unwrap_err()), "PB5010", "{bad}");
    }
}

#[test]
fn instances_are_created_renamed_duplicated_and_deleted() {
    let world = World::new();
    let instances = world.instances();
    assert_eq!(instances.list().unwrap(), Vec::<String>::new());
    let first = instances.create("first").unwrap();
    world.change(&first, &[add("cat.lights")]);
    assert_eq!(code(&instances.create("first").unwrap_err()), "PB5011");
    fs::create_dir_all(first.data().join("cat.lights")).unwrap();
    fs::write(first.data().join("cat.lights/save.json"), "7").unwrap();

    let second = instances.duplicate("first", "second").unwrap();
    assert_eq!(installed(&second), ["cat.lights 2.0.0"]);
    assert_eq!(
        fs::read(second.data().join("cat.lights/save.json")).unwrap(),
        b"7"
    );
    assert_eq!(
        code(&instances.duplicate("first", "second").unwrap_err()),
        "PB5011"
    );

    fs::create_dir_all(world.home.folder().join("launch")).unwrap();
    fs::write(world.home.launch_file("first"), "loader=x").unwrap();
    let renamed = instances.rename("first", "main").unwrap();
    assert_eq!(installed(&renamed), ["cat.lights 2.0.0"]);
    assert!(!world.home.launch_file("first").exists());
    assert_eq!(instances.list().unwrap(), ["main", "second"]);

    instances.delete("main").unwrap();
    assert_eq!(instances.list().unwrap(), ["second"]);
    let missing = instances.open("secnod").unwrap_err();
    assert_eq!(code(&missing), "PB5012");
    assert!(missing.help[0].contains("`second`"), "{:?}", missing.help);
    assert_eq!(code(&instances.delete("../home").unwrap_err()), "PB5010");
}

#[test]
fn a_mod_comes_and_goes_with_what_it_needs() {
    let world = World::new();
    let empty = world.instances().create("main").unwrap();
    let catalog = world.catalog();
    let context = world.context(Some(&catalog));
    let planned = empty
        .plan(&[add("bob.highway")], context, Task::quiet())
        .unwrap();
    assert_eq!(
        steps(&planned),
        ["install ann.skins 1.1.0", "install bob.highway 0.1.0"]
    );
    assert_eq!(planned.steps[0].needed_by, ["highway"]);
    assert_eq!(planned.steps[1].needed_by, Vec::<String>::new());
    assert_eq!(planned.steps[0].trust, Trust::Checked);
    assert_eq!(planned.steps[0].side, Side::Client);
    assert!(planned.download_size > 0);
    assert_eq!(
        world.instances().open("main").unwrap(),
        empty,
        "planning changes nothing"
    );

    let instance = planned.apply(context, Task::quiet()).unwrap();
    assert_eq!(
        world.instances().open("main").unwrap(),
        instance,
        "it is stored as returned"
    );
    assert_eq!(
        installed(&instance),
        ["ann.skins 1.1.0", "bob.highway 0.1.0"]
    );
    let skins = instance.find(&id("ann.skins")).unwrap();
    Unpacked::open(&world.home.cache(), &skins.sha256)
        .unwrap()
        .unwrap()
        .verify(Task::quiet())
        .unwrap();

    assert!(
        world
            .plan(&instance, &[add("bob.highway")])
            .unwrap()
            .is_empty()
    );
    let problem = failure(world.plan(&instance, &[Change::Remove(id("ann.skins"))]));
    assert_eq!(code(&problem), "PB5007");
    assert!(
        problem.help[0].contains("another mod needs it"),
        "{:?}",
        problem.help
    );

    let planned = world
        .plan(&instance, &[Change::Remove(id("bob.highway"))])
        .unwrap();
    assert_eq!(
        steps(&planned),
        ["remove ann.skins 1.1.0", "remove bob.highway 0.1.0"]
    );
    // Once the player wants the skins as well, they stay.
    let instance = world.change(
        &instance,
        &[add("ann.skins"), Change::Remove(id("bob.highway"))],
    );
    assert_eq!(installed(&instance), ["ann.skins 1.1.0"]);
    assert_eq!(world.instances().clean_cache().unwrap(), 1);
}

#[test]
fn versions_only_change_when_asked() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let old = Change::Add {
        id: id("ann.skins"),
        version: "=1.0.0".parse().unwrap(),
    };
    let instance = world.change(&instance, &[old, add("cat.lights")]);
    // Accept every version again; the installed one is kept.
    let instance = world.change(&instance, &[add("ann.skins")]);
    assert_eq!(
        installed(&instance),
        ["ann.skins 1.0.0", "cat.lights 2.0.0"]
    );

    world.publish("cat.lights", "2.1.0", "");
    let instance = world.change(&instance, &[add("bob.highway")]);
    let planned = world
        .plan(&instance, &[Change::Update(id("ann.skins"))])
        .unwrap();
    assert_eq!(steps(&planned), ["replace ann.skins 1.0.0 1.1.0"]);
    let instance = world.change(&instance, &[Change::UpdateAll]);
    assert_eq!(
        installed(&instance),
        ["ann.skins 1.1.0", "bob.highway 0.1.0", "cat.lights 2.1.0"]
    );
    let unknown = failure(world.plan(&instance, &[Change::Update(id("ann.skin"))]));
    assert_eq!(code(&unknown), "PB5007");
    assert_eq!(
        code(&failure(world.plan(&instance, &[add("no.such_mod")]))),
        "PB5002"
    );
}

#[test]
fn replaced_versions_go_unless_another_instance_uses_them() {
    let world = World::new();
    let old = Change::Add {
        id: id("ann.skins"),
        version: "=1.0.0".parse().unwrap(),
    };
    let stored = || {
        let all = Unpacked::all(&world.home.cache());
        let mut all: Vec<_> = all
            .iter()
            .map(|unpacked| format!("{} {}", unpacked.manifest.id, unpacked.manifest.version))
            .collect();
        all.sort();
        all
    };
    let catalog = world.catalog();
    let context = world.context(Some(&catalog));
    let update = |name: &str| {
        let instance = world.instances().open(name).unwrap();
        let planned = instance
            .plan(
                &[add("ann.skins"), Change::UpdateAll],
                context,
                Task::quiet(),
            )
            .unwrap();
        planned.apply(context, Task::quiet()).unwrap();
        world.instances().clean_replaced(&planned).unwrap();
        planned
    };
    for name in ["one", "two"] {
        let instance = world.instances().create(name).unwrap();
        world.change(&instance, &[old.clone(), add("cat.lights")]);
    }
    let one = world.instances().open("one").unwrap();
    world.change(&one, &[Change::Remove(id("cat.lights"))]);
    assert_eq!(stored(), ["ann.skins 1.0.0", "cat.lights 2.0.0"]);

    assert!(update("one").download_size > 0);
    let expected = ["ann.skins 1.0.0", "ann.skins 1.1.0", "cat.lights 2.0.0"];
    assert_eq!(
        stored(),
        expected,
        "the other instance still needs the old one"
    );
    let planned = update("two");
    assert_eq!(steps(&planned), ["replace ann.skins 1.0.0 1.1.0"]);
    assert_eq!(planned.download_size, 0, "it is there already");
    assert_eq!(stored(), ["ann.skins 1.1.0", "cat.lights 2.0.0"]);

    // A mod that was only removed can come back without a download.
    let two = world.instances().open("two").unwrap();
    let two = world.change(&two, &[Change::Remove(id("cat.lights"))]);
    assert_eq!(stored(), ["ann.skins 1.1.0", "cat.lights 2.0.0"]);
    let planned = world.plan(&two, &[add("cat.lights")]).unwrap();
    assert_eq!(planned.download_size, 0);
}

#[test]
fn a_player_sees_where_a_mod_connects_to() {
    let world = World::new();
    let hosts = |hosts: &[&str]| format!("[internet]\nhosts = {hosts:?}\n");
    let instance = world.instances().create("main").unwrap();
    world.publish("dan.chat", "1.0.0", &hosts(&["a.org"]));
    let says = |instance: &Instance, change: Change| -> Vec<Option<String>> {
        let planned = world.plan(instance, &[change]).unwrap();
        planned.steps.iter().map(Step::internet).collect()
    };
    assert_eq!(
        says(&instance, add("dan.chat")),
        [Some("It connects to a.org.".to_owned())]
    );
    assert_eq!(says(&instance, add("cat.lights")), [None]);
    let instance = world.change(&instance, &[add("dan.chat")]);
    assert_eq!(
        says(&instance, Change::Disable(id("dan.chat"))),
        [None],
        "nothing new comes"
    );

    // One more, one less, and none any more.
    world.publish("dan.chat", "1.1.0", &hosts(&["a.org", "b.org"]));
    let text = "It connects to a.org and b.org. New in this version: b.org.";
    assert_eq!(says(&instance, Change::UpdateAll), [Some(text.to_owned())]);
    let instance = world.change(&instance, &[Change::UpdateAll]);
    world.publish("dan.chat", "1.2.0", &hosts(&["b.org"]));
    let text = "It connects to b.org.";
    assert_eq!(says(&instance, Change::UpdateAll), [Some(text.to_owned())]);
    world.publish("dan.chat", "1.3.0", "");
    assert_eq!(says(&instance, Change::UpdateAll), [None]);
}

#[test]
fn disabled_mods_stay_installed_and_keep_their_version() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let instance = world.change(
        &instance,
        &[add("cat.lights"), add("bob.highway"), add("ann.skins")],
    );
    let planned = world
        .plan(&instance, &[Change::Disable(id("cat.lights"))])
        .unwrap();
    assert_eq!(steps(&planned), ["disable cat.lights"]);
    let disabled = world.change(&instance, &[Change::Disable(id("cat.lights"))]);
    assert_eq!(
        installed(&disabled),
        ["ann.skins 1.1.0", "bob.highway 0.1.0", "-cat.lights 2.0.0"]
    );

    world.publish("cat.lights", "2.1.0", "");
    let planned = world
        .plan(&disabled, &[Change::Enable(id("cat.lights"))])
        .unwrap();
    assert_eq!(steps(&planned), ["enable cat.lights"], "not an update");

    let needed = failure(world.plan(&instance, &[Change::Disable(id("ann.skins"))]));
    assert_eq!(code(&needed), "PB5006");
    assert!(needed.message.contains("highway needs it"), "{needed}");
    let both = [
        Change::Disable(id("ann.skins")),
        Change::Disable(id("bob.highway")),
    ];
    assert_eq!(world.plan(&instance, &both).unwrap().steps.len(), 2);
}

#[test]
fn revoked_and_incompatible_versions_are_avoided() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let broken = Compatibility::Broken {
        reason: "the lights stay dark".into(),
    };
    world
        .publisher
        .add_game("build1", "1", "1.0", b"index")
        .unwrap();
    let newest = Version::new(1, 1, 0);
    world
        .publisher
        .set_compatibility("build1", &id("ann.skins"), &newest, broken)
        .unwrap();
    let instance = world.change(&instance, &[add("ann.skins")]);
    assert_eq!(installed(&instance), ["ann.skins 1.0.0"]);

    world
        .publisher
        .revoke(Advisory {
            id: id("cat.lights"),
            versions: Requirement::any(),
            reason: "it deletes saves".into(),
            severity: Danger::Critical,
            published: now(),
        })
        .unwrap();
    let problem = failure(world.plan(&instance, &[add("cat.lights")]));
    assert_eq!(
        problem.message,
        "lights 2.0.0 was withdrawn: it deletes saves"
    );
}

#[test]
fn a_withdrawn_mod_stays_but_does_not_come_back() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let old = Change::Add {
        id: id("ann.skins"),
        version: "=1.0.0".parse().unwrap(),
    };
    let instance = world.change(&instance, &[old, add("cat.lights")]);
    let instance = world.change(&instance, &[add("ann.skins")]);
    let everything = Change::Import(instance.share().0);
    let advisory = Advisory {
        id: id("cat.lights"),
        versions: "=2.0.0".parse().unwrap(),
        reason: "it deletes saves".into(),
        severity: Danger::Critical,
        published: now(),
    };
    world.publisher.revoke(advisory).unwrap();

    let update = |name: &str| Change::Update(id(name));
    let planned = world.plan(&instance, &[update("ann.skins")]).unwrap();
    assert_eq!(steps(&planned), ["replace ann.skins 1.0.0 1.1.0"]);
    let [note] = &planned.notes[..] else {
        panic!("{:?}", planned.notes)
    };
    assert_eq!((code(note), note.is_error()), ("PB5004", false));
    assert_eq!(note.message, "lights 2.0.0 was withdrawn: it deletes saves");
    let withdrawn = |result| failure(result).message.contains("was withdrawn");
    assert!(withdrawn(world.plan(&instance, &[update("cat.lights")])));

    // Its files are not downloaded again.
    let sha256 = &instance.find(&id("cat.lights")).unwrap().sha256;
    Unpacked::remove(&world.home.cache(), sha256).unwrap();
    assert!(world.plan(&instance, &[Change::Repair]).unwrap().is_empty());

    let without = world.change(&instance, &[Change::Disable(id("cat.lights"))]);
    assert!(
        world.plan(&without, &[]).unwrap().notes.is_empty(),
        "nobody starts it"
    );
    assert!(withdrawn(
        world.plan(&without, &[Change::Enable(id("cat.lights"))])
    ));
    let other = world.instances().create("other").unwrap();
    assert!(
        withdrawn(world.plan(&other, &[everything])),
        "it is not there yet"
    );

    world.publish("cat.lights", "2.0.1", "");
    let planned = world.plan(&instance, &[]).unwrap();
    assert_eq!(
        steps(&planned),
        ["replace cat.lights 2.0.0 2.0.1"],
        "the new one is better"
    );
    assert!(planned.notes.is_empty());
}

#[test]
fn a_local_folder_wins_over_the_registry_and_follows_its_changes() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let source = world.folder.path().join("my skins");
    testing::mod_folder(&source, "ann.skins", "1.2.0-dev", "");
    let changes = [Change::AddLocal(source.clone()), add("cat.lights")];
    let last = [changes[0].clone(), add("ann.skins")];
    let planned = world.plan(&instance, &last).unwrap();
    assert_eq!(
        steps(&planned),
        ["install ann.skins 1.1.0"],
        "the last word counts"
    );
    let instance = world.change(&instance, &changes);
    assert_eq!(
        installed(&instance),
        ["ann.skins 1.2.0-dev", "cat.lights 2.0.0"]
    );
    assert_eq!(instance.find(&id("ann.skins")).unwrap().trust, Trust::Local);

    assert!(
        world.plan(&instance, &[]).unwrap().is_empty(),
        "packing is deterministic"
    );
    fs::write(source.join("skins.dll"), testing::managed_dll("changed")).unwrap();
    let planned = world.plan(&instance, &[]).unwrap();
    assert_eq!(steps(&planned), ["replace ann.skins 1.2.0-dev 1.2.0-dev"]);
    let instance = world.change(&instance, &[]);

    // The folder is gone: what is installed still works, but it cannot be added again.
    fs::remove_dir_all(&source).unwrap();
    assert!(world.plan(&instance, &[]).unwrap().is_empty());
    assert_eq!(
        code(&failure(world.plan(&instance, &[Change::AddLocal(source)]))),
        "PB5015"
    );
    let instance = world.change(&instance, &[add("ann.skins")]);
    assert_eq!(
        installed(&instance),
        ["ann.skins 1.1.0", "cat.lights 2.0.0"]
    );
}

#[test]
fn local_mods_follow_the_same_rules_as_published_ones() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let source = world.folder.path().join("bad");
    testing::mod_folder(&source, "eve.bad", "1.0.0", "");
    fs::write(source.join("setup.exe"), "MZ").unwrap();
    let problem = failure(world.plan(&instance, &[Change::AddLocal(source.clone())]));
    assert_eq!(code(&problem), "PB1105");
    fs::remove_file(source.join("setup.exe")).unwrap();

    let file = world.folder.path().join(format!("bad.{EXTENSION}"));
    testing::pack(&source, &file).unwrap();
    let instance = world.change(&instance, &[Change::AddLocal(file.clone())]);
    assert_eq!(installed(&instance), ["eve.bad 1.0.0"]);
    // Another mod in the same place is not silently taken for this one.
    testing::mod_folder(&world.folder.path().join("other"), "eve.other", "1.0.0", "");
    testing::pack(&world.folder.path().join("other"), &file).unwrap();
    assert_eq!(code(&failure(world.plan(&instance, &[]))), "PB5015");
}

#[test]
fn a_file_says_which_mod_has_to_be_there_first() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let local = |id: &str, extra: &str| {
        let source = world.folder.path().join(id);
        testing::mod_folder(&source, id, "1.0.0", extra);
        Change::AddLocal(source)
    };
    let addon = local(
        "eve.addon",
        "[dependencies]\n\"eve.base\" = \"^1\"\n\"ann.skins\" = \"^1\"",
    );
    let problems = instance
        .plan(
            std::slice::from_ref(&addon),
            world.context(None),
            Task::quiet(),
        )
        .unwrap_err();
    let messages: Vec<_> = problems
        .iter()
        .map(|problem| problem.message.as_str())
        .collect();
    let expected = ["ann.skins", "eve.base"]
        .map(|id| format!("addon needs the mod `{id}`, which is not there"));
    assert_eq!(messages, expected, "all are named");
    assert_eq!(
        problems[1].help,
        ["add the file of `eve.base` first, then addon"]
    );
    let problem = failure(world.plan(&instance, std::slice::from_ref(&addon)));
    assert_eq!(
        (code(&problem), problem.message),
        ("PB5001", expected[1].clone())
    );

    let instance = world.change(&instance, &[local("eve.base", "")]);
    assert!(instance.has_mods_on());
    let off = world.change(&instance, &[Change::Disable(id("eve.base"))]);
    assert!(!off.has_mods_on());
    let problem = failure(world.plan(&off, std::slice::from_ref(&addon)));
    assert_eq!(code(&problem), "PB5006");
    assert_eq!(problem.message, "base is disabled, but addon needs it");

    let instance = world.change(&instance, &[addon]);
    assert_eq!(
        installed(&instance),
        ["ann.skins 1.1.0", "eve.base 1.0.0", "eve.addon 1.0.0"]
    );
    let without = failure(world.plan(&instance, &[Change::Remove(id("eve.base"))]));
    assert_eq!(without.message, expected[1]);
    assert_eq!(without.help, ["remove addon first, or switch it off"]);
}

#[test]
fn an_outdated_plan_is_not_applied() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let catalog = world.catalog();
    let context = world.context(Some(&catalog));
    let planned = instance
        .plan(&[add("cat.lights")], context, Task::quiet())
        .unwrap();
    let changed = world.change(&instance, &[add("ann.skins")]);
    let problem = planned.apply(context, Task::quiet()).unwrap_err();
    assert_eq!(code(&problem), "PB5014");
    assert_eq!(world.instances().open("main").unwrap(), changed);

    let planned = changed
        .plan(&[add("cat.lights")], context, Task::quiet())
        .unwrap();
    world.instances().delete("main").unwrap();
    assert_eq!(
        code(&planned.apply(context, Task::quiet()).unwrap_err()),
        "PB5014"
    );
    assert_eq!(
        world.instances().list().unwrap(),
        Vec::<String>::new(),
        "it does not come back"
    );
}

#[test]
fn a_draft_only_exists_after_its_first_change() {
    let world = World::new();
    let instances = world.instances();
    let catalog = world.catalog();
    let context = world.context(Some(&catalog));
    let draft = instances.draft("party").unwrap();
    let planned = draft
        .plan(&[add("cat.lights")], context, Task::quiet())
        .unwrap();
    assert!(!draft.folder().exists());
    let instance = planned.apply(context, Task::quiet()).unwrap();
    assert_eq!(instances.open("party").unwrap(), instance);
    assert_eq!(installed(&instance), ["cat.lights 2.0.0"]);

    // Somebody else took the name while the player was asked.
    assert_eq!(code(&instances.draft("party").unwrap_err()), "PB5011");
    let planned = instances
        .draft("next")
        .unwrap()
        .plan(&[], context, Task::quiet())
        .unwrap();
    let other = instances.create("next").unwrap();
    assert_eq!(
        code(&planned.apply(context, Task::quiet()).unwrap_err()),
        "PB5014"
    );
    assert_eq!(instances.open("next").unwrap(), other);
}

#[test]
fn a_failed_download_leaves_the_instance_alone() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let catalog = world.catalog();
    let context = world.context(Some(&catalog));
    let planned = instance
        .plan(&[add("bob.highway")], context, Task::quiet())
        .unwrap();
    let versions = catalog
        .versions(&id("bob.highway"), Task::quiet())
        .unwrap()
        .unwrap();
    let name = format!("{}.patchbay", versions.versions[0].sha256);
    let file = world.folder.path().join("v1/files").join(name);
    let mut content = fs::read(&file).unwrap();
    *content.last_mut().unwrap() ^= 1;
    fs::write(&file, content).unwrap();
    assert_eq!(
        code(&planned.apply(context, Task::quiet()).unwrap_err()),
        "PB5105"
    );
    assert_eq!(world.instances().open("main").unwrap(), instance);

    let stop = std::sync::atomic::AtomicBool::new(true);
    let task = Task::new(&|_| {}, &stop);
    assert_eq!(code(&planned.apply(context, task).unwrap_err()), "PB6002");
}

#[test]
fn damage_is_repaired_from_the_registry() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let instance = world.change(&instance, &[add("cat.lights"), add("ann.skins")]);
    let folder = |mod_id: &str| {
        world
            .home
            .cache()
            .join(&instance.find(&id(mod_id)).unwrap().sha256)
    };
    fs::write(
        folder("cat.lights").join("lights.dll"),
        testing::managed_dll("evil"),
    )
    .unwrap();
    fs::remove_dir_all(folder("ann.skins")).unwrap();
    let planned = world.plan(&instance, &[Change::Repair]).unwrap();
    assert_eq!(
        steps(&planned),
        ["reinstall ann.skins 1.1.0", "reinstall cat.lights 2.0.0"]
    );
    let repaired = world.change(&instance, &[Change::Repair]);
    assert_eq!(repaired, instance);
    for name in ["cat.lights", "ann.skins"] {
        let sha256 = &repaired.find(&id(name)).unwrap().sha256;
        Unpacked::open(&world.home.cache(), sha256)
            .unwrap()
            .unwrap()
            .verify(Task::quiet())
            .unwrap();
    }
    assert!(world.plan(&repaired, &[Change::Repair]).unwrap().is_empty());
}

#[test]
fn installed_mods_can_be_managed_offline() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    let instance = world.change(&instance, &[add("cat.lights"), add("bob.highway")]);
    let disable = [Change::Disable(id("cat.lights"))];
    let planned = instance
        .plan(&disable, world.context(None), Task::quiet())
        .unwrap();
    assert_eq!(steps(&planned), ["disable cat.lights"]);
    let instance = planned.apply(world.context(None), Task::quiet()).unwrap();
    let add_skins = instance
        .plan(&[add("ann.skins")], world.context(None), Task::quiet())
        .unwrap();
    assert!(add_skins.is_empty(), "it is there already");

    // With a remembered catalog whose details were never loaded, on another computer so to speak.
    fs::remove_dir_all(world.home.registry("test")).unwrap();
    world.catalog();
    fs::remove_dir_all(world.folder.path().join("v1/mods")).unwrap();
    let cached = world.client().cached(now()).unwrap();
    let context = world.context(Some(&cached));
    let enable = instance.plan(&[Change::Enable(id("cat.lights"))], context, Task::quiet());
    assert_eq!(steps(&enable.unwrap()), ["enable cat.lights"]);
    let update = instance.plan(&[Change::UpdateAll], context, Task::quiet());
    assert_eq!(
        code(&failure(update)),
        "PB5101",
        "an update must not pretend to be complete"
    );
}

#[test]
fn a_shared_text_leads_to_the_same_mods() {
    let world = World::new();
    let instances = world.instances();
    let mine = instances.create("mine").unwrap();
    let old = Change::Add {
        id: id("ann.skins"),
        version: "<1.1".parse().unwrap(),
    };
    let mine = world.change(&mine, &[old, add("bob.highway"), add("cat.lights")]);
    let mine = world.change(
        &mine,
        &[Change::Disable(id("cat.lights")), add("ann.skins")],
    );
    let source = world.folder.path().join("local");
    testing::mod_folder(&source, "me.local", "1.0.0", "");
    let mine = world.change(&mine, &[Change::AddLocal(source)]);

    let (shared, missing) = mine.share();
    assert_eq!(missing, [id("me.local")]);
    let text = shared.to_text();
    assert!(
        !text.contains("me.local") && !text.contains("local\\"),
        "no paths: {text}"
    );
    let received = Shared::parse(&text).unwrap();
    assert_eq!(received, shared);

    let theirs = instances.create("theirs").unwrap();
    let theirs = world.change(&theirs, &[Change::Import(received)]);
    assert_eq!(installed(&theirs), ["ann.skins 1.0.0", "bob.highway 0.1.0"]);
    let lights = &theirs.wanted()[&id("cat.lights")];
    assert!(
        !lights.enabled,
        "wanted, and installed as soon as it is enabled"
    );
    let theirs = world.change(&theirs, &[Change::Enable(id("cat.lights"))]);
    assert_eq!(theirs.installed().len(), 3);
}

#[test]
fn strange_shared_texts_are_refused() {
    let long = format!("format = 1\nname = \"a\"\n#{}", "x".repeat(300_000));
    for (text, expected) in [
        ("hello", "PB5016"),
        ("", "PB5016"),
        ("format = 2\nname = \"a\"", "PB5016"),
        ("format = 1\nname = \"../../x\"", "PB5010"),
        (
            "format = 1\nname = \"a\"\n[mods.\"UPPER.case\"]\nversion = \"*\"\nenabled = true",
            "PB5016",
        ),
        (
            "format = 1\nname = \"a\"\n[mods.\"a1.bc\"]\nversion = \"*\"\nenabled = true\nlocal = \"C:\\\\x\"",
            "PB5016",
        ),
        (&long, "PB5016"),
    ] {
        let short = &text[..text.len().min(60)];
        assert_eq!(code(&Shared::parse(text).unwrap_err()), expected, "{short}");
    }
}

#[test]
fn damaged_instance_files_are_reported_and_not_replaced() {
    let world = World::new();
    let instance = world.instances().create("main").unwrap();
    for (name, text) in [
        ("instance.toml", "format = 1\nmods = 3"),
        ("instance.toml", "format = 7\nnew = true"),
        ("patchbay.lock", "not toml ["),
    ] {
        let path = instance.folder().join(name);
        let good = fs::read(&path).unwrap();
        fs::write(&path, text).unwrap();
        assert_eq!(
            code(&world.instances().open("main").unwrap_err()),
            "PB5013",
            "{text}"
        );
        assert_eq!(
            code(&world.instances().clean_cache().unwrap_err()),
            "PB5013"
        );
        fs::write(&path, good).unwrap();
    }
    world.instances().open("main").unwrap();
}
