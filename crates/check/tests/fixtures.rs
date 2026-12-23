//! Real mods, compiled from `tests/fixtures`.
//!
//! In a fixture `//~ PB2002` marks a line at which this diagnostic is expected, and `// expect: PB4013`
//! one that has no place. `// hosts: "a.org"` lists sites. Nothing else may be reported. Every `#if NAME` is compiled as a mod of its
//! own, together with what is outside of all of them. `// harm: text` is what `signs_of_harm` has to say about
//! it; without that line it must not accuse anybody.

// Without the path, rustfmt would look into tests/fixtures.
#[path = "support"]
mod support {
    pub mod game;
    pub mod sdk;
}

use patchbay_check::{Checked, Context, check_mod, signs_of_harm};
use patchbay_core::diagnostic::Severity;
use std::path::PathBuf;
use support::sdk::{WORLD, fixtures, load, manifest};

#[derive(Default)]
struct Case {
    /// Of the `#if`, empty for a file without any.
    name: String,
    /// Code and line, 0 for a problem without a place.
    expected: Vec<(String, usize)>,
    side: String,
    hosts: Option<String>,
    harm: Option<String>,
    has_entry: bool,
    is_optimized: bool,
}

fn cases(text: &str) -> Vec<Case> {
    let mut names: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("#if "))
        .collect();
    if names.is_empty() {
        names.push("");
    }
    names.into_iter().map(|name| case(text, name)).collect()
}

fn case(text: &str, name: &str) -> Case {
    let mut case = Case {
        name: name.to_owned(),
        side: "client".to_owned(),
        ..Case::default()
    };
    let mut region = "";
    for (index, line) in text.lines().enumerate() {
        match line.strip_prefix("#if ") {
            Some(started) => region = started,
            None if line == "#endif" => region = "",
            None => {}
        }
        if !region.is_empty() && region != name {
            continue;
        }
        let trimmed = line.trim();
        if let Some((_, codes)) = line.split_once("//~ ") {
            case.expected.extend(
                codes
                    .split_whitespace()
                    .map(|code| (code.to_owned(), index + 1)),
            );
        } else if let Some(code) = trimmed.strip_prefix("// expect: ") {
            case.expected.push((code.to_owned(), 0));
        } else if let Some(side) = trimmed.strip_prefix("// side: ") {
            case.side = side.to_owned();
        } else if let Some(hosts) = trimmed.strip_prefix("// hosts: ") {
            case.hosts = Some(hosts.to_owned());
        } else if let Some(harm) = trimmed.strip_prefix("// harm: ") {
            case.harm = Some(harm.to_owned());
        } else if trimmed == "// own entry" {
            case.has_entry = true;
        }
    }
    case.expected.sort();
    case
}

/// Where the diagnostics are, except for the note that the build is another one.
fn reported(checked: &Checked, file: &str) -> Vec<(String, usize)> {
    let mut found: Vec<_> = checked
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.severity != Severity::Note)
        .map(|diagnostic| {
            let line = diagnostic
                .labels
                .iter()
                .find(|label| label.primary && label.file.name.ends_with(file))
                .map_or(0, |label| label.span.start.line);
            (diagnostic.code.id.to_owned(), line)
        })
        .collect();
    found.sort();
    found
}

fn check(file: &str, case: &Case) -> Result<(), String> {
    let mut sources = vec![fixtures().join(file)];
    if !case.has_entry {
        sources.push(fixtures().join("shared/Entry.cs"));
    }
    let name = format!(
        "{}{}",
        file.trim_end_matches(".cs"),
        if case.name.is_empty() { "" } else { "_" }
    ) + &case.name;
    let mut compiler = WORLD.compiler();
    compiler.options = vec![
        "/unsafe".to_owned(),
        format!(
            "/define:{}",
            if case.name.is_empty() {
                "NONE_OF_THEM"
            } else {
                &case.name
            }
        ),
    ];
    if case.is_optimized {
        compiler.options.push("/optimize+".to_owned());
    }
    let dll = compiler.compile(
        &name,
        if case.is_optimized {
            "release"
        } else {
            "debug"
        },
        &sources,
    );

    let side = format!("side = \"{}\"", case.side);
    let hosts = case
        .hosts
        .as_ref()
        .map(|hosts| format!("\n\n[internet]\nhosts = [{hosts}]"));
    let rest = format!("abilities = []{}", hosts.unwrap_or_default());
    let manifest = manifest("tester.fixture", &[&format!("{name}.dll")], &side, &rest);
    let subject = patchbay_check::Mod::new(manifest, vec![load(&dll)]).with_sources(fixtures());
    let checked = check_mod(&subject, &Context::new(&WORLD.game, &WORLD.platform));

    let found = reported(&checked, file);
    let details: Vec<String> = checked
        .diagnostics
        .iter()
        .map(|problem| {
            format!(
                "    {} {} {:?} {:?}",
                problem.code.id, problem.message, problem.notes, problem.help
            )
        })
        .collect();
    if found != case.expected {
        return Err(format!(
            "{file} {} (optimized: {}): expected {:?}, found {found:?}\n{}",
            case.name,
            case.is_optimized,
            case.expected,
            details.join("\n")
        ));
    }
    let harm = signs_of_harm(&subject, &checked.diagnostics);
    let is_right = match &case.harm {
        Some(expected) => matches!(&harm[..], [found] if found.contains(expected)),
        None => harm.is_empty(),
    };
    if !is_right {
        return Err(format!(
            "{file} {}: expected harm {:?}, found {harm:?}",
            case.name, case.harm
        ));
    }
    Ok(())
}

#[test]
fn every_fixture_gets_exactly_the_expected_diagnostics() {
    let mut work: Vec<(String, Case)> = Vec::new();
    for entry in std::fs::read_dir(fixtures()).unwrap() {
        let path: PathBuf = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "cs") {
            let file = path.file_name().unwrap().to_str().unwrap().to_owned();
            let text = std::fs::read_to_string(&path).unwrap();
            // Authors ship both, and the IL differs.
            for is_optimized in [false, true] {
                work.extend(cases(&text).into_iter().map(|case| {
                    (
                        file.clone(),
                        Case {
                            is_optimized,
                            ..case
                        },
                    )
                }));
            }
        }
    }
    assert!(work.len() > 60, "only {} fixtures", work.len());
    std::sync::LazyLock::force(&WORLD);
    // The compiler takes a second to start, so several run at once.
    let next = std::sync::atomic::AtomicUsize::new(0);
    let problems = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..12 {
            scope.spawn(|| {
                while let Some((file, case)) =
                    work.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let result = std::panic::catch_unwind(|| check(file, case));
                    match result {
                        Ok(Ok(())) => {}
                        Ok(Err(problem)) => problems.lock().unwrap().push(problem),
                        Err(_) => problems
                            .lock()
                            .unwrap()
                            .push(format!("{file} {}: see above", case.name)),
                    }
                }
            });
        }
    });
    let problems = problems.into_inner().unwrap();
    assert!(
        problems.is_empty(),
        "{} of {} fixtures:\n{}",
        problems.len(),
        work.len(),
        problems.join("\n")
    );
}
