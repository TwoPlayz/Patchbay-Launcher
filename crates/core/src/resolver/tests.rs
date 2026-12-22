use super::*;
use crate::testing;

/// A registry in memory.
#[derive(Default)]
struct World(BTreeMap<ModId, Vec<Candidate>>);

impl World {
    /// `extra` is the end of the manifest: dependencies and so on.
    fn add(mut self, id: &str, version: &str, extra: &str) -> Self {
        let manifest = Manifest::parse(&testing::manifest(id, version, extra)).unwrap();
        let candidate = Candidate {
            manifest,
            availability: Availability::Available,
        };
        self.0
            .entry(id.parse().unwrap())
            .or_default()
            .push(candidate);
        self
    }

    fn mark(mut self, availability: Availability) -> Self {
        // The one added last.
        let id = self
            .0
            .values()
            .flatten()
            .last()
            .unwrap()
            .manifest
            .id
            .clone();
        self.0
            .get_mut(&id)
            .unwrap()
            .last_mut()
            .unwrap()
            .availability = availability;
        self
    }

    fn resolve(
        &self,
        wanted: &[(&str, &str)],
        locked: &[(&str, &str)],
    ) -> Result<Ordered, Diagnostic> {
        let request = Request {
            wanted: wanted
                .iter()
                .map(|(id, need)| (id.parse().unwrap(), need.parse().unwrap()))
                .collect(),
            locked: locked
                .iter()
                .map(|(id, version)| (id.parse().unwrap(), version.parse().unwrap()))
                .collect(),
            patchbay: Version::new(0, 1, 0),
        };
        resolve(&request, self, Task::quiet())
    }

    /// `skins 1.0.0, highway 2.0.0` in load order.
    fn chosen(&self, wanted: &[(&str, &str)], locked: &[(&str, &str)]) -> String {
        let ordered = self.resolve(wanted, locked).unwrap();
        let names: Vec<_> = ordered
            .mods
            .iter()
            .map(|m| format!("{} {}", m.manifest.name, m.manifest.version))
            .collect();
        names.join(", ")
    }

    fn refusal(&self, wanted: &[(&str, &str)]) -> Diagnostic {
        self.resolve(wanted, &[])
            .expect_err("there should be no solution")
    }
}

impl Candidates for World {
    fn candidates(&self, id: &ModId) -> Result<Vec<Candidate>, Diagnostic> {
        Ok(self.0.get(id).cloned().unwrap_or_default())
    }
}

fn needs(id: &str, requirement: &str) -> String {
    format!("[dependencies]\n\"{id}\" = \"{requirement}\"")
}

#[test]
fn newest_versions_and_dependencies_first() {
    let world = World::default()
        .add("ann.highway", "1.0.0", "")
        .add("ann.highway", "1.10.0", &needs("bob.skins", ">=1, <2"))
        .add("ann.highway", "1.9.0", "")
        .add("bob.skins", "1.4.0", &needs("cat.base", "*"))
        .add("bob.skins", "2.0.0", "")
        .add("cat.base", "0.1.0", "")
        .add("dan.unrelated", "1.0.0", "");
    let chosen = world.chosen(&[("ann.highway", "*")], &[]);
    assert_eq!(chosen, "base 0.1.0, skins 1.4.0, highway 1.10.0");
    let ordered = world.resolve(&[("ann.highway", "*")], &[]).unwrap();
    let uses = |at: usize| {
        ordered.mods[at]
            .uses
            .iter()
            .map(ModId::as_str)
            .collect::<Vec<_>>()
    };
    assert_eq!(uses(1), ["cat.base"]);
    assert_eq!(uses(2), ["bob.skins"], "only direct uses");
}

#[test]
fn locked_versions_stay_until_something_needs_another() {
    let world = World::default()
        .add("bob.skins", "1.0.0", "")
        .add("bob.skins", "1.1.0", "")
        .add("bob.skins", "1.2.0", "")
        .add("ann.highway", "1.0.0", &needs("bob.skins", ">=1.1"));
    assert_eq!(
        world.chosen(&[("bob.skins", "*")], &[("bob.skins", "1.0.0")]),
        "skins 1.0.0"
    );
    let both = [("bob.skins", "*"), ("ann.highway", "*")];
    assert_eq!(
        world.chosen(&both, &[("bob.skins", "1.0.0")]),
        "skins 1.2.0, highway 1.0.0"
    );
    assert_eq!(
        world.chosen(&both, &[("bob.skins", "1.1.0")]),
        "skins 1.1.0, highway 1.0.0"
    );
}

#[test]
fn an_older_version_is_used_if_the_newest_does_not_fit() {
    let world = World::default()
        .add("ann.highway", "2.0.0", &needs("cat.base", ">=2"))
        .add("ann.highway", "1.0.0", &needs("cat.base", ">=1"))
        .add("bob.skins", "1.0.0", &needs("cat.base", "<2"))
        .add("cat.base", "1.5.0", "")
        .add("cat.base", "2.0.0", "");
    let chosen = world.chosen(&[("ann.highway", "*"), ("bob.skins", "*")], &[]);
    assert_eq!(chosen, "base 1.5.0, highway 1.0.0, skins 1.0.0");
}

#[test]
fn yanked_and_incompatible_stay_only_where_locked() {
    let skins = |availability: Availability| {
        World::default()
            .add("bob.skins", "1.0.0", "")
            .add("bob.skins", "1.1.0", "")
            .mark(availability)
    };
    let (wanted, locked) = ([("bob.skins", "*")], [("bob.skins", "1.1.0")]);
    for availability in [
        Availability::Yanked,
        Availability::Incompatible("no".into()),
    ] {
        assert_eq!(
            skins(availability.clone()).chosen(&wanted, &[]),
            "skins 1.0.0"
        );
        assert_eq!(skins(availability).chosen(&wanted, &locked), "skins 1.1.0");
    }
    let revoked = skins(Availability::Revoked("steals cookies".into()));
    assert_eq!(
        revoked.chosen(&wanted, &locked),
        "skins 1.0.0",
        "any other version is better"
    );
    assert_eq!(
        revoked.chosen(&[("bob.skins", ">=1.1")], &locked),
        "skins 1.1.0"
    );
    let problem = revoked.refusal(&[("bob.skins", ">=1.1")]);
    assert!(
        problem
            .message
            .contains("1.1.0 was withdrawn: steals cookies"),
        "{problem}"
    );
}

#[test]
fn a_revoked_version_does_not_keep_others_from_changing() {
    // `mark` takes the last one by name.
    let world = World::default()
        .add("bob.skins", "1.0.0", &needs("ann.base", "*"))
        .mark(Availability::Revoked("no".into()))
        .add("ann.base", "1.0.0", "")
        .add("ann.highway", "1.0.0", "")
        .add("ann.highway", "1.1.0", "");
    let wanted = [("ann.highway", "*"), ("bob.skins", "*")];
    let chosen = world.chosen(&wanted, &[("bob.skins", "1.0.0")]);
    assert_eq!(
        chosen, "base 1.0.0, highway 1.1.0, skins 1.0.0",
        "with what it needs"
    );
    assert!(world.refusal(&wanted).message.contains("was withdrawn"));
}

#[test]
fn the_advice_fits_the_reason() {
    let advice = |availability: Availability| {
        let world = World::default()
            .add("bob.skins", "1.0.0", "")
            .mark(availability);
        world.refusal(&[("bob.skins", "*")]).help.concat()
    };
    assert!(advice(Availability::Revoked("no".into())).starts_with("remove it"));
    assert!(advice(Availability::Yanked).contains("author"));
    assert!(advice(Availability::Incompatible("no".into())).contains("wait for an update"));
}

#[test]
fn prereleases_are_only_used_when_asked_for() {
    let world = World::default()
        .add("bob.skins", "1.0.0", "")
        .add("bob.skins", "1.1.0-beta.1", "");
    assert_eq!(world.chosen(&[("bob.skins", "*")], &[]), "skins 1.0.0");
    assert_eq!(
        world.chosen(&[("bob.skins", ">=1.1.0-beta.1")], &[]),
        "skins 1.1.0-beta.1"
    );
    let locked = [("bob.skins", "1.1.0-beta.1")];
    assert_eq!(
        world.chosen(&[("bob.skins", "*")], &locked),
        "skins 1.1.0-beta.1"
    );
}

#[test]
fn optional_mods_are_not_installed_but_restricted() {
    let optional = "[optional]\n\"bob.stats\" = \">=1, <2\"";
    let world = World::default()
        .add("ann.highway", "1.0.0", optional)
        .add("bob.stats", "1.5.0", "")
        .add("bob.stats", "2.0.0", "");
    assert_eq!(world.chosen(&[("ann.highway", "*")], &[]), "highway 1.0.0");
    let both = [("ann.highway", "*"), ("bob.stats", "*")];
    assert_eq!(world.chosen(&both, &[]), "stats 1.5.0, highway 1.0.0");
    let ordered = world.resolve(&both, &[]).unwrap();
    assert_eq!(ordered.mods[1].uses, ["bob.stats".parse().unwrap()]);
    let problem = world.refusal(&[("ann.highway", "*"), ("bob.stats", ">=2")]);
    let expected =
        "you want stats >=2, but highway 1.0.0 works together with stats only in >=1, <2";
    assert_eq!(problem.message, expected);
}

#[test]
fn conflicts_apply_only_to_installed_mods_and_the_given_versions() {
    let conflict = "[conflicts]\n\"bob.highway\" = { version = \"<2\", reason = \"same method\" }";
    let world = World::default()
        .add("ann.highway", "1.0.0", conflict)
        .add("bob.highway", "1.0.0", "")
        .add("cat.fix", "1.0.0", &needs("bob.highway", "*"));
    assert_eq!(world.chosen(&[("ann.highway", "*")], &[]), "highway 1.0.0");
    let problem = world.refusal(&[("ann.highway", "*"), ("bob.highway", "*")]);
    assert_eq!(
        problem.message,
        "highway 1.0.0 does not work together with highway <2 (same method)"
    );
    // The same through a dependency.
    let problem = world.refusal(&[("ann.highway", "*"), ("cat.fix", "*")]);
    assert!(
        problem.message.contains("does not work together"),
        "{problem}"
    );
    let with_new = world.add("bob.highway", "2.0.0", "");
    let both = [("ann.highway", "*"), ("cat.fix", "*")];
    assert_eq!(
        with_new.chosen(&both, &[]),
        "highway 1.0.0, highway 2.0.0, fix 1.0.0"
    );
}

#[test]
fn contradictions_are_explained() {
    let world = World::default()
        .add("ann.fancy_highway", "1.2.0", &needs("cat.noteskins", ">=2"))
        .add("bob.retro_pack", "0.9.0", &needs("cat.noteskins", "<2"))
        .add("bob.retro_pack", "0.8.0", &needs("cat.noteskins", "<2"))
        .add("cat.noteskins", "1.0.0", "")
        .add("cat.noteskins", "2.0.0", "");
    let problem = world.refusal(&[("ann.fancy_highway", "*"), ("bob.retro_pack", "*")]);
    assert_eq!(problem.code.id, "PB5001");
    assert_eq!(
        problem.message,
        "fancy_highway 1.2.0 needs noteskins >=2, but \
         retro_pack 0.8.0 and 0.9.0 need noteskins <2"
    );
    assert_eq!(
        problem.notes,
        [
            "you want fancy_highway",
            "you want retro_pack",
            "fancy_highway 1.2.0 needs noteskins >=2",
            "retro_pack 0.8.0 and 0.9.0 need noteskins <2",
        ]
    );

    // Two steps away from what the player asked for.
    let world = world.add("dan.show", "1.0.0", &needs("bob.retro_pack", "=0.9.0"));
    let problem = world.refusal(&[("ann.fancy_highway", "*"), ("dan.show", "*")]);
    assert!(
        problem
            .notes
            .contains(&"show 1.0.0 needs retro_pack =0.9.0".to_owned())
    );
    assert!(
        problem.message.contains("needs noteskins >=2, but"),
        "{problem}"
    );
}

#[test]
fn missing_things_are_named() {
    let world = World::default()
        .add("ann.highway", "1.0.0", &needs("cat.skins", ">=2"))
        .add("bob.other", "1.0.0", &needs("dan.gone", "*"))
        .add("cat.skins", "1.0.0", "")
        .add("cat.skins", "1.3.0", "");
    let problem = world.refusal(&[("ann.highway", "*")]);
    assert_eq!(
        problem.message,
        "highway 1.0.0 needs skins >=2, but the newest version is 1.3.0"
    );
    let problem = world.refusal(&[("bob.other", "*")]);
    assert!(
        problem
            .message
            .ends_with("there is no mod `dan.gone` in the registry"),
        "{problem}"
    );
    assert_eq!(world.refusal(&[("eve.typo", "*")]).code.id, "PB5002");
}

#[test]
fn a_mod_for_a_newer_patchbay_is_explained() {
    let mut world = World::default().add("ann.highway", "1.0.0", "");
    let manifest = &mut world.0.values_mut().next().unwrap()[0].manifest;
    manifest.game.patchbay = ">=0.2".parse().unwrap();
    let problem = world.refusal(&[("ann.highway", "*")]);
    let expected = "highway 1.0.0 needs Patchbay >=0.2, but this is Patchbay 0.1.0";
    assert_eq!(problem.message, expected);
    assert!(problem.help[0].contains("update Patchbay"));
}

#[test]
fn circles_are_found_and_optional_ones_broken() {
    let world = World::default()
        .add("ann.aa", "1.0.0", &needs("bob.bb", "*"))
        .add("bob.bb", "1.0.0", &needs("cat.cc", "*"))
        .add("cat.cc", "1.0.0", &needs("bob.bb", "*"));
    let problem = world.refusal(&[("ann.aa", "*")]);
    assert_eq!(problem.code.id, "PB5003");
    assert!(problem.message.ends_with("bb → cc → bb"), "{problem}");

    let world = World::default()
        .add("ann.aa", "1.0.0", "[optional]\n\"bob.bb\" = \"*\"")
        .add("bob.bb", "1.0.0", "[optional]\n\"ann.aa\" = \"*\"");
    let ordered = world
        .resolve(&[("ann.aa", "*"), ("bob.bb", "*")], &[])
        .unwrap();
    assert!(ordered.mods[0].uses.is_empty());
    assert_eq!(ordered.mods[1].uses, ["ann.aa".parse().unwrap()]);
    assert_eq!(ordered.notes[0].code.id, "PB5018");
}

/// Many mods with many versions that nearly all exclude each other: the search must stay fast.
#[test]
fn a_hard_case_ends_quickly() {
    let mut world = World::default();
    for major in 1..=30 {
        for name in ["aa", "bb", "cc", "dd", "ee"] {
            let other = needs("base.core", &format!("={}", 31 - major));
            world = world.add(&format!("ann.{name}"), &format!("{major}.0.0"), &other);
        }
        world = world.add("base.core", &format!("{major}.0.0"), "");
    }
    // `ee` only accepts the lowest core, which forces everything else down to one combination.
    world = world.add("zed.last", "1.0.0", &needs("base.core", "=7"));
    let wanted: Vec<_> = ["ann.aa", "ann.bb", "ann.cc", "ann.dd", "ann.ee", "zed.last"]
        .into_iter()
        .map(|id| (id, "*"))
        .collect();
    let start = std::time::Instant::now();
    let chosen = world.chosen(&wanted, &[]);
    assert!(
        chosen.starts_with("core 7.0.0, aa 24.0.0, bb 24.0.0"),
        "{chosen}"
    );
    assert!(start.elapsed().as_secs() < 5);
}
