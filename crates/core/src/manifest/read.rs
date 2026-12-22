//! From TOML text to a [`Manifest`], with a position for every problem.

use super::*;
use crate::version::parse_version;
use toml::Spanned;
use toml::de::{DeTable, DeValue};

/// Real manifests have one or two KiB.
const MAX_SIZE: usize = 256 * 1024;

pub fn parse(text: &str, name: &str) -> Result<ManifestFile, Vec<Diagnostic>> {
    let source = SourceFile::new(name, text);
    if text.len() > MAX_SIZE {
        return Err(vec![Diagnostic::new(
            &codes::MANIFEST_SYNTAX,
            format!("{name} is larger than {} KiB", MAX_SIZE / 1024),
        )]);
    }
    let root = DeTable::parse(text).map_err(|error| {
        let diagnostic = Diagnostic::new(&codes::MANIFEST_SYNTAX, error.message());
        vec![match error.span() {
            Some(bytes) => diagnostic.at(&source, source.span(bytes)),
            None => diagnostic,
        }]
    })?;

    let mut reader = Reader {
        source,
        places: HashMap::new(),
        problems: Vec::new(),
    };
    let manifest = reader.manifest(root.get_ref());
    let Reader {
        source,
        places,
        mut problems,
    } = reader;
    let file = ManifestFile {
        manifest,
        source,
        places,
    };
    file.manifest
        .find_problems(&mut |Place(section, key, index), problem| {
            // A value that is missing or has the wrong type was reported already.
            let located = file.locate(problem, &section, &key, index);
            if !located.labels.is_empty() {
                problems.push(located);
            }
        });
    if problems.is_empty() {
        return Ok(file);
    }
    problems.sort_by_key(|problem| problem.labels.first().map(|label| label.span.start));
    Err(problems)
}

struct Reader {
    source: Arc<SourceFile>,
    places: HashMap<Place, Range<usize>>,
    problems: Vec<Diagnostic>,
}

/// A table of the file; an absent one behaves like an empty one.
struct Section<'a, 'i> {
    name: &'static str,
    /// Where to point if a key is missing.
    header: Range<usize>,
    table: Option<&'a DeTable<'i>>,
}

type Value<'a, 'i> = &'a Spanned<DeValue<'i>>;

impl Reader {
    fn manifest(&mut self, root: &DeTable) -> Manifest {
        const SECTIONS: &[&str] = &[
            "mod",
            "code",
            "internet",
            "dependencies",
            "optional",
            "conflicts",
            "game",
        ];
        self.refuse_unknown(root, SECTIONS, "section");

        let main = self.section(root, "mod", true);
        self.refuse_unknown_keys(
            &main,
            &[
                "id",
                "name",
                "version",
                "description",
                "authors",
                "license",
                "website",
                "tags",
                "side",
                "icon",
                "readme",
            ],
        );
        let game = self.section(root, "game", true);
        self.refuse_unknown_keys(&game, &["patchbay", "builds"]);
        let code = self.section(root, "code", false);
        self.refuse_unknown_keys(&code, &["main", "libraries", "abilities"]);
        let internet = self.section(root, "internet", false);
        self.refuse_unknown_keys(&internet, &["hosts"]);

        // Placeholders below are never returned: whatever leads to one was reported as a problem.
        Manifest {
            id: self
                .parsed(&main, "id", &codes::MOD_ID, |text| text.parse())
                .unwrap_or_else(|| ModId("unknown.unknown".to_owned())),
            name: self.required_text(&main, "name"),
            version: self
                .parsed(&main, "version", &codes::VERSION, parse_version)
                .unwrap_or_else(|| Version::new(0, 0, 0)),
            description: self.required_text(&main, "description"),
            authors: self.required_list(&main, "authors"),
            license: self.text(&main, "license"),
            website: self.text(&main, "website"),
            tags: self.list(&main, "tags"),
            side: self.side(&main),
            icon: self.required_text(&main, "icon"),
            readme: self.required_text(&main, "readme"),
            code: code.table.is_some().then(|| ManifestCode {
                main: self.required_text(&code, "main"),
                libraries: self.list(&code, "libraries"),
                abilities: self.list(&code, "abilities"),
            }),
            dependencies: self.requirements(root, "dependencies"),
            optional: self.requirements(root, "optional"),
            conflicts: self.conflicts(root),
            game: ManifestGame {
                patchbay: self
                    .parsed(&game, "patchbay", &codes::REQUIREMENT, |text| text.parse())
                    .unwrap_or_else(Requirement::any),
                builds: self.list(&game, "builds"),
            },
            internet: internet.table.is_some().then(|| ManifestInternet {
                hosts: self.required_list(&internet, "hosts"),
            }),
        }
    }

    fn problem(&mut self, diagnostic: Diagnostic, bytes: Range<usize>) {
        let span = self.source.span(bytes);
        self.problems.push(diagnostic.at(&self.source, span));
    }

    fn section<'a, 'i>(
        &mut self,
        root: &'a DeTable<'i>,
        name: &'static str,
        required: bool,
    ) -> Section<'a, 'i> {
        let Some((key, value)) = root.get_key_value(name) else {
            if required {
                // There is no line to point at, so point at the end of the file.
                let end = self
                    .source
                    .text
                    .as_ref()
                    .map_or(0, |text| text.trim_end().len());
                let problem = Diagnostic::new(
                    &codes::MANIFEST_MISSING_KEY,
                    format!("the section [{name}] is missing"),
                );
                self.problem(problem, end..end);
            }
            return Section {
                name,
                header: 0..0,
                table: None,
            };
        };
        let table = value.get_ref().as_table();
        if table.is_none() {
            self.wrong_type(name, "a section", value);
        }
        Section {
            name,
            header: key.span(),
            table,
        }
    }

    fn refuse_unknown(&mut self, table: &DeTable, known: &[&str], what: &str) {
        for key in table.keys() {
            let name: &str = key.get_ref();
            if !known.contains(&name) {
                let problem = Diagnostic::new(
                    &codes::MANIFEST_UNKNOWN_KEY,
                    format!("there is no {what} `{name}`"),
                )
                .suggest(name, known.iter().copied());
                let problem = if problem.help.is_empty() {
                    problem.help(format!("possible here: {}", known.join(", ")))
                } else {
                    problem
                };
                self.problem(problem, key.span());
            }
        }
    }

    fn refuse_unknown_keys(&mut self, section: &Section, known: &[&str]) {
        if let Some(table) = section.table {
            self.refuse_unknown(table, known, "key");
        }
    }

    fn wrong_type(&mut self, name: &str, expected: &str, value: Value) {
        let actual = match value.get_ref() {
            DeValue::String(_) => "a text",
            DeValue::Integer(_) | DeValue::Float(_) => "a number",
            DeValue::Boolean(_) => "true or false",
            DeValue::Datetime(_) => "a date",
            DeValue::Array(_) => "a list",
            DeValue::Table(_) => "a table",
        };
        let problem = Diagnostic::new(
            &codes::MANIFEST_WRONG_TYPE,
            format!("`{name}` must be {expected}, but it is {actual}"),
        );
        self.problem(problem, value.span());
    }

    fn missing(&mut self, section: &Section, key: &str) {
        // Without the section, its own absence is the only thing worth reporting.
        if section.table.is_some() {
            let problem = Diagnostic::new(
                &codes::MANIFEST_MISSING_KEY,
                format!("`{key}` is missing in [{}]", section.name),
            );
            self.problem(problem, section.header.clone());
        }
    }

    fn text(&mut self, section: &Section, key: &str) -> Option<String> {
        let value = section.table?.get(key)?;
        self.places
            .insert(Place::key(section.name, key), value.span());
        let text = value.get_ref().as_str().map(str::to_owned);
        if text.is_none() {
            self.places.remove(&Place::key(section.name, key));
            self.wrong_type(key, "a text", value);
        }
        text
    }

    fn required_text(&mut self, section: &Section, key: &str) -> String {
        if section.table.is_some_and(|table| !table.contains_key(key)) {
            self.missing(section, key);
        }
        self.text(section, key).unwrap_or_default()
    }

    fn parsed<T>(
        &mut self,
        section: &Section,
        key: &str,
        code: &'static crate::diagnostic::Code,
        parse: impl Fn(&str) -> Result<T, String>,
    ) -> Option<T> {
        if section.table.is_some_and(|table| !table.contains_key(key)) {
            self.missing(section, key);
        }
        let text = self.text(section, key)?;
        let bytes = self.places[&Place::key(section.name, key)].clone();
        parse(&text)
            .map_err(|problem| self.problem(Diagnostic::new(code, problem), bytes))
            .ok()
    }

    fn side(&mut self, section: &Section) -> Side {
        let written = section
            .table
            .is_some_and(|table| table.contains_key("side"));
        let side = written.then(|| self.parsed(section, "side", &codes::SIDE, |text| text.parse()));
        side.flatten().unwrap_or_default()
    }

    fn list(&mut self, section: &Section, key: &str) -> Vec<String> {
        let Some(value) = section.table.and_then(|table| table.get(key)) else {
            return Vec::new();
        };
        let Some(items) = value.get_ref().as_array() else {
            self.wrong_type(key, "a list like [\"...\"]", value);
            return Vec::new();
        };
        self.places
            .insert(Place::key(section.name, key), value.span());
        let mut texts = Vec::new();
        for item in items.iter() {
            match item.get_ref().as_str() {
                Some(text) => {
                    let place = Place::item(section.name, key, texts.len());
                    self.places.insert(place, item.span());
                    texts.push(text.to_owned());
                }
                None => self.wrong_type(key, "a list of texts", item),
            }
        }
        texts
    }

    fn required_list(&mut self, section: &Section, key: &str) -> Vec<String> {
        if section.table.is_some_and(|table| !table.contains_key(key)) {
            self.missing(section, key);
        }
        self.list(section, key)
    }

    /// Goes through a section whose keys are mod ids.
    fn mods<T>(
        &mut self,
        root: &DeTable,
        name: &'static str,
        mut read: impl FnMut(&mut Self, &ModId, Value) -> Option<T>,
    ) -> BTreeMap<ModId, T> {
        let section = self.section(root, name, false);
        let mut found = BTreeMap::new();
        for (key, value) in section.table.into_iter().flatten() {
            let id = match key.get_ref().parse::<ModId>() {
                Ok(id) => id,
                Err(problem) => {
                    let problem = Diagnostic::new(&codes::MOD_ID, problem);
                    // Without quotation marks TOML reads `ann.skins` as a table `ann`.
                    let nested = value
                        .get_ref()
                        .as_table()
                        .and_then(|table| table.keys().next());
                    let problem = match nested {
                        Some(inner) if !key.get_ref().contains('.') => problem.help(format!(
                            "write the id in quotation marks: \"{}.{}\"",
                            key.get_ref(),
                            inner.get_ref()
                        )),
                        _ => problem,
                    };
                    self.problem(problem, key.span());
                    continue;
                }
            };
            self.places
                .insert(Place::key(name, id.as_str()), key.span());
            if let Some(value) = read(self, &id, value) {
                found.insert(id, value);
            }
        }
        found
    }

    fn requirement(&mut self, name: &str, value: Value) -> Option<Requirement> {
        let Some(text) = value.get_ref().as_str() else {
            self.wrong_type(name, "a text like \">=1.2, <2\"", value);
            return None;
        };
        text.parse()
            .map_err(|problem: String| {
                self.problem(Diagnostic::new(&codes::REQUIREMENT, problem), value.span());
            })
            .ok()
    }

    fn requirements(&mut self, root: &DeTable, name: &'static str) -> BTreeMap<ModId, Requirement> {
        self.mods(root, name, |reader, id, value| {
            reader.requirement(id.as_str(), value)
        })
    }

    fn conflicts(&mut self, root: &DeTable) -> BTreeMap<ModId, Conflict> {
        self.mods(root, "conflicts", |reader, id, value| {
            let Some(table) = value.get_ref().as_table() else {
                let expected = "a table like { version = \"*\", reason = \"...\" }";
                reader.wrong_type(id.as_str(), expected, value);
                return None;
            };
            reader.refuse_unknown(table, &["version", "reason"], "key");
            let version = match table.get("version") {
                Some(version) => reader.requirement("version", version)?,
                None => {
                    let problem = Diagnostic::new(
                        &codes::MANIFEST_MISSING_KEY,
                        format!("`version` is missing for `{id}`"),
                    )
                    .help("write version = \"*\" if no version works");
                    reader.problem(problem, value.span());
                    return None;
                }
            };
            let reason = table.get("reason").and_then(|reason| {
                let text = reason.get_ref().as_str().map(str::to_owned);
                if text.is_none() {
                    reader.wrong_type("reason", "a text", reason);
                }
                text
            });
            Some(Conflict { version, reason })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagnostic::render_human;

    const EXAMPLE: &str = r#"
[mod]
id = "yourname.fancy_highway"
name = "Fancy Highway"
version = "1.2.0"
description = "One line for the store."
authors = ["Your Name"]
license = "MIT"
website = "https://example.org/fancy"
tags = ["visual"]
icon = "icon.png"
readme = "README.md"

[code]
main = "FancyHighway.dll"
libraries = []
abilities = []

[dependencies]
"someone.noteskins" = ">=1.0, <2"
[optional]
"someone.stats" = ">=0.3"
[conflicts]
"other.highway" = { version = "*", reason = "both replace the highway" }

[game]
patchbay = ">=0.1, <0.2"
builds = []
"#;

    /// Codes and lines of all problems after replacing one part of the example.
    fn problems(from: &str, to: &str) -> Vec<(&'static str, usize)> {
        assert!(EXAMPLE.contains(from), "the example has no {from}");
        let result = Manifest::parse(&EXAMPLE.replacen(from, to, 1));
        let problems = result.expect_err("the change should be refused");
        problems
            .iter()
            .map(|p| (p.code.id, p.labels[0].span.start.line))
            .collect()
    }

    #[test]
    fn the_documented_example_is_valid() {
        let manifest = Manifest::parse(EXAMPLE).unwrap();
        assert_eq!(manifest.id.as_str(), "yourname.fancy_highway");
        assert_eq!(manifest.id.author(), "yourname");
        assert_eq!(manifest.dlls().collect::<Vec<_>>(), ["FancyHighway.dll"]);
        let conflict = manifest.conflicts.values().next().unwrap();
        assert_eq!(conflict.reason.as_deref(), Some("both replace the highway"));
        assert!(manifest.check().is_ok());
    }

    #[test]
    fn the_canonical_form_is_stable_and_complete() {
        let manifest = Manifest::parse(EXAMPLE).unwrap();
        let expected = concat!(
            r#"{"id":"yourname.fancy_highway","name":"Fancy Highway","version":"1.2.0","#,
            r#""description":"One line for the store.","authors":["Your Name"],"license":"MIT","#,
            r#""website":"https://example.org/fancy","tags":["visual"],"side":"client","icon":"icon.png","#,
            r#""readme":"README.md","code":{"main":"FancyHighway.dll","libraries":[],"#,
            r#""abilities":[]},"dependencies":{"someone.noteskins":">=1.0, <2"},"#,
            r#""optional":{"someone.stats":">=0.3"},"conflicts":{"other.highway":{"version":"*","#,
            r#""reason":"both replace the highway"}},"game":{"patchbay":">=0.1, <0.2","builds":[]}}"#,
        );
        assert_eq!(manifest.to_json(), expected);
        assert_eq!(
            serde_json::from_str::<Manifest>(expected).unwrap(),
            manifest
        );
        // Order and spacing in the file do not matter.
        let reordered = EXAMPLE
            .replace("license = \"MIT\"\n", "")
            .replace("[code]", "\n[code] # comment")
            .replace("[mod]\n", "[mod]\nlicense   =   'MIT'\n")
            .replace(">=1.0, <2", ">= 1.0,<2");
        assert_eq!(Manifest::parse(&reordered).unwrap().to_json(), expected);
    }

    #[test]
    fn the_sites_of_a_mod_are_part_of_it() {
        let sites = "[internet]\nhosts = [\"irc-ws.chat.twitch.tv\", \"api.twitch.tv\"]\n";
        let manifest = Manifest::parse(&format!("{EXAMPLE}{sites}")).unwrap();
        assert_eq!(manifest.hosts(), ["irc-ws.chat.twitch.tv", "api.twitch.tv"]);
        let json = manifest.to_json();
        let end = r#","internet":{"hosts":["irc-ws.chat.twitch.tv","api.twitch.tv"]}}"#;
        assert!(json.ends_with(end), "{json}");
        assert_eq!(serde_json::from_str::<Manifest>(&json).unwrap(), manifest);
        assert!(Manifest::parse(EXAMPLE).unwrap().hosts().is_empty());

        // What comes from elsewhere, such as the list of a registry, follows the same rules.
        let other = json.replace("api.twitch.tv", "192.168.0.1");
        let other: Manifest = serde_json::from_str(&other).unwrap();
        assert_eq!(other.check().unwrap_err()[0].code.id, "PB1018");
    }

    #[test]
    fn a_mod_is_client_side_unless_it_says_otherwise() {
        let side = |line: &str| {
            Manifest::parse(&EXAMPLE.replace("tags = [\"visual\"]", line))
                .unwrap()
                .side
        };
        assert_eq!(side(""), Side::Client);
        assert_eq!(side("side = \"client\""), Side::Client);
        assert_eq!(side("side = \"lobby\""), Side::Lobby);
    }

    #[test]
    fn a_content_mod_needs_no_code() {
        let start = EXAMPLE.find("[code]").unwrap();
        let end = EXAMPLE.find("[dependencies]").unwrap();
        let text = format!("{}{}", &EXAMPLE[..start], &EXAMPLE[end..]);
        assert_eq!(Manifest::parse(&text).unwrap().code, None);
    }

    #[test]
    fn unknown_keys_come_with_a_suggestion_and_a_place() {
        let text = EXAMPLE.replace("version = \"1.2.0\"", "versoin = \"1.2.0\"");
        let problems = ManifestFile::parse(&text, "patchbay.toml").unwrap_err();
        let shown: String = problems.iter().map(|p| render_human(p, false)).collect();
        let unknown = "\
error[PB1002]: there is no key `versoin`
 --> patchbay.toml:5:1
  |
5 | versoin = \"1.2.0\"
  | ^^^^^^^
  |
  = help: did you mean `version`?
";
        assert!(shown.contains(unknown), "{shown}");
        assert!(shown.contains("`version` is missing in [mod]"), "{shown}");
        assert_eq!(problems.len(), 2);
        assert_eq!(
            super::tests::problems("[dependencies]", "[dependancies]"),
            [("PB1002", 19)]
        );
    }

    #[test]
    fn every_rule_points_at_its_line() {
        let long = |n: usize| "x".repeat(n);
        let name = |value: &str| format!("name = \"{value}\"");
        let hosts = |n| {
            (0..n)
                .map(|i| format!("\"a{i}.org\""))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let cases: &[(&str, String, &str, usize)] = &[
            ("[mod]", "[mod".into(), "PB1001", 2),
            ("yourname.fancy_highway", "Your.Name".into(), "PB1005", 3),
            ("yourname.fancy_highway", "a.fancy".into(), "PB1005", 3),
            (
                "yourname.fancy_highway",
                format!("ab.{}", long(33)),
                "PB1005",
                3,
            ),
            ("yourname.fancy_highway", "fancy".into(), "PB1005", 3),
            ("yourname.fancy_highway", "a_b.c_d.e_f".into(), "PB1005", 3),
            ("name = \"Fancy Highway\"", name(""), "PB1008", 4),
            ("name = \"Fancy Highway\"", name(&long(65)), "PB1008", 4),
            ("name = \"Fancy Highway\"", name("a\\nb"), "PB1008", 4),
            ("name = \"Fancy Highway\"", name("a\\u202Eb"), "PB1008", 4),
            ("name = \"Fancy Highway\"", "name = 5".into(), "PB1004", 4),
            ("1.2.0", "1.2".into(), "PB1006", 5),
            ("One line for the store.", long(201), "PB1008", 6),
            ("[\"Your Name\"]", "\"Your Name\"".into(), "PB1004", 7),
            ("[\"Your Name\"]", "[]".into(), "PB1008", 7),
            ("\"MIT\"", "\"MIT License\"".into(), "PB1015", 8),
            ("https://example", "http://example".into(), "PB1009", 9),
            (
                "https://example.org",
                "https://example.org@evil.example".into(),
                "PB1009",
                9,
            ),
            ("\"visual\"", "\"visuals\"".into(), "PB1010", 10),
            ("\"visual\"", "\"visual\", \"visual\"".into(), "PB1010", 10),
            (
                "tags = [\"visual\"]",
                "side = \"server\"".into(),
                "PB1017",
                10,
            ),
            ("tags = [\"visual\"]", "side = 1".into(), "PB1004", 10),
            ("\"icon.png\"", "\"../icon.png\"".into(), "PB1012", 11),
            ("\"icon.png\"", "\"icon.jpg\"".into(), "PB1012", 11),
            ("\"FancyHighway.dll\"", "\"C:/x.dll\"".into(), "PB1012", 15),
            (
                "\"FancyHighway.dll\"",
                "\"StageTour.dll\"".into(),
                "PB1012",
                15,
            ),
            (
                "libraries = []",
                "libraries = [\"fancyhighway.dll\"]".into(),
                "PB1012",
                16,
            ),
            (
                "abilities = []",
                "abilities = [\"network\"]".into(),
                "PB1011",
                17,
            ),
            (">=1.0, <2", "1.0".into(), "PB1007", 20),
            (
                "\"someone.noteskins\"",
                "someone.noteskins".into(),
                "PB1005",
                20,
            ),
            (
                "someone.stats",
                "yourname.fancy_highway".into(),
                "PB1013",
                22,
            ),
            ("someone.stats", "someone.noteskins".into(), "PB1013", 22),
            ("version = \"*\", ", String::new(), "PB1003", 24),
            (
                "{ version = \"*\", reason = \"both replace the highway\" }",
                "\"*\"".into(),
                "PB1004",
                24,
            ),
            (
                "builds = []",
                "builds = []\n[internet]".into(),
                "PB1003",
                29,
            ),
            (
                "builds = []",
                "builds = []\n[internet]\nhosts = \"a.org\"".into(),
                "PB1004",
                30,
            ),
            (
                "builds = []",
                "builds = []\n[internet]\nhosts = []".into(),
                "PB1018",
                30,
            ),
            (
                "builds = []",
                "builds = []\n[internet]\nhosts = [\"*\"]".into(),
                "PB1018",
                30,
            ),
            (
                "builds = []",
                format!("[internet]\nhosts = [{}]", hosts(11)),
                "PB1018",
                29,
            ),
            (
                "builds = []",
                "[internet]\nhosts = [\"a.org\",\n\"a.org\"]".into(),
                "PB1018",
                30,
            ),
            (
                "builds = []",
                "[internet]\nhosts = [\"a.org\"]\nports = [1]".into(),
                "PB1002",
                30,
            ),
            ("builds = []", "builds = [27382270]".into(), "PB1004", 28),
            (
                "builds = []",
                "builds = [\"27382270\"]".into(),
                "PB1014",
                28,
            ),
        ];
        for (from, to, code, line) in cases {
            assert_eq!(problems(from, to), [(*code, *line)], "{from} -> {to}");
        }
    }

    #[test]
    fn missing_sections_are_reported_once() {
        let problems = Manifest::parse("").unwrap_err();
        let messages: Vec<_> = problems.iter().map(|p| p.message.as_str()).collect();
        assert_eq!(
            messages,
            [
                "the section [mod] is missing",
                "the section [game] is missing"
            ]
        );
    }

    #[test]
    fn licence_expressions() {
        for good in [
            "MIT",
            "MIT OR Apache-2.0",
            "(MIT AND BSD-3-Clause) OR GPL-2.0+",
            "GPL-3.0-only WITH x",
        ] {
            assert!(is_spdx(good), "{good}");
        }
        for bad in ["", "OR", "MIT OR", "(MIT", "MIT)", "MIT/Apache", "()"] {
            assert!(!is_spdx(bad), "{bad}");
        }
    }
}
