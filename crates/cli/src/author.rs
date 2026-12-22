//! Commands for people who make mods.

use crate::args::{Check, Start};
use crate::context::Context;
use crate::output::{Failure, Outcome, report, show_problems, typed, with_progress};
use crate::project::{Project, check_file};
use crate::{dotnet, others, player, template};
use patchbay_core::diagnostic::{self, Diagnostic, Format, Severity, codes, summary};
use patchbay_core::files::{self, WorkFolder};
use patchbay_core::instance::{Change, Instances};
use patchbay_core::package::{EXTENSION, Package};
use patchbay_core::{ModId, Task, install};
use patchbay_gameapi::{GameApi, MethodDef, TypeId, TypeKind};
use std::path::{Path, PathBuf};

/// More results than this are not read by anybody.
const SHOWN: usize = 25;

pub fn bindings(context: &Context) -> Outcome {
    let components = context.index_components()?;
    let installed = context.find_game()?;
    if context.read_index(&installed.build).is_err() {
        // Without version.dll the game would start normally.
        install::install(&installed.game.folder, &components.proxy(), &context.home)?;
        println!("Installed: version.dll and patchbay.ini in the folder of the game");
        println!("Looking at the game. It is started for a moment.");
    }
    with_progress(|task| context.create_bindings(&installed, &components, task))?;
    println!("Installed build of the game: {}", installed.build);
    println!(
        "Bindings: {}",
        context.home.bindings(&installed.build).display()
    );
    println!("Build your mods again to compile them against it: patchbay build");
    Ok(())
}

pub fn new(context: &Context, id: &ModId, folder: Option<PathBuf>) -> Outcome {
    let folder = template::create(id, folder)?;
    println!("Created {}", folder.display());
    // With this an editor understands the project at once. Without it, the first build does it.
    if let Ok(installed) = context.find_game()
        && context.check_bindings(&installed.build).is_ok()
    {
        Project::open(&folder)?.connect(context, &installed)?;
        println!(
            "\nNext:\n  cd {}\n  patchbay build\n  patchbay run",
            typed(&folder)
        );
    } else {
        println!(
            "\nNext:\n  patchbay setup\n  cd {}\n  patchbay build",
            typed(&folder)
        );
    }
    Ok(())
}

pub fn build(context: &Context, folder: &Path) -> Outcome {
    let project = Project::open(folder)?;
    build_and_check(context, &project)?;
    println!("The mod is fine. `patchbay run` starts the game with it.");
    Ok(())
}

/// Compiles the project if it is one. Afterwards the mod has no errors.
fn build_and_check(context: &Context, project: &Project) -> Outcome {
    // Mistakes in there are better shown before the compiler has its say.
    project.manifest()?;
    let installed = context.find_game()?;
    if let Some(csproj) = &project.csproj {
        // Other files of Patchbay need new bindings.
        context.components()?;
        context.check_bindings(&installed.build)?;
        project.connect(context, &installed)?;
        dotnet::build(context, csproj)?;
    }
    let problems = project.check(context, &installed.build)?;
    show_problems(&problems);
    if let Some(summary) = summary(&problems) {
        eprintln!("{summary}");
    }
    if problems.iter().any(Diagnostic::is_error) {
        Err(Failure::Reported)
    } else {
        Ok(())
    }
}

pub fn check(context: &Context, arguments: &Check) -> Outcome {
    let Check {
        path,
        build,
        format,
    } = arguments;
    // An editor asks right after it has compiled the mod.
    if *format != Format::Msbuild
        && path.is_dir()
        && let Some(source) = Project::open(path)?.changed_source()
    {
        eprintln!(
            "note: {} was changed after the mod was compiled",
            source.display()
        );
        eprintln!("  = help: run `patchbay build`; this only looks at the DLL from before\n");
    }
    let find = || -> Outcome<Vec<Diagnostic>> {
        let compiled_for = match build {
            Some(build) => build.clone(),
            None => context.find_game()?.build,
        };
        let mut problems = if path
            .extension()
            .is_some_and(|extension| extension == EXTENSION)
        {
            check_file(context, &compiled_for, path)?
        } else {
            Project::open(path)?.check(context, &compiled_for)?
        };
        // This is how an editor asks, for the build the project was connected with. After an update
        // of the game everything would look fine there for ever.
        if *format == Format::Msbuild
            && context
                .find_game()
                .is_ok_and(|installed| installed.build != compiled_for)
        {
            let problem = "the game was updated, but the mod is still compiled against the old one";
            problems.push(
                Diagnostic::new(&codes::BINDINGS_MISSING, problem)
                    .severity(Severity::Warning)
                    .help("run `patchbay build` in this folder"),
            );
        }
        Ok(problems)
    };
    match find() {
        // An editor or a script has to see these in the same form.
        Ok(problems) | Err(Failure::Problems(problems)) => {
            report(&problems, *format)?;
            if matches!(format, Format::Human { .. }) && problems.is_empty() {
                println!("No problems found.");
            }
            Ok(())
        }
        Err(failure) => Err(failure),
    }
}

pub fn pack(context: &Context, folder: &Path, output: Option<PathBuf>) -> Outcome {
    let project = Project::open(folder)?;
    build_and_check(context, &project)?;
    let (output, package) = write_package(&project, output)?;
    println!(
        "{}\nsha256 {}\n{}",
        output.display(),
        package.sha256,
        size(package.size)
    );
    println!("\nGive this file to players, or submit it to a registry.");
    Ok(())
}

fn write_package(project: &Project, output: Option<PathBuf>) -> Outcome<(PathBuf, Package)> {
    let source = project.package_source()?;
    let write = |file: &Path| with_progress(|task| source.write(file, task));
    if let Some(output) = output {
        let package = write(&output)?;
        return Ok((output, package));
    }
    let output = project.default_package(&source.manifest.manifest);
    if output.is_file() {
        // Others may have it already, and a version must stay what it is.
        let work = WorkFolder::new(&std::env::temp_dir())?;
        let new = write(&work.path().join("package"))?.sha256;
        if new != files::sha256_file(&output, "Comparing", Task::quiet())? {
            return Err(Failure::Message(format!(
                "{} is there already, with other contents. If somebody has that file, raise \
                 `version` in patchbay.toml. If nobody has it, delete it and pack again",
                output.display()
            )));
        }
    }
    let package = write(&output)?;
    Ok((output, package))
}

pub fn run(context: &Context, folder: &Path, instance: &str, start: &Start) -> Outcome {
    let project = Project::open(folder)?;
    build_and_check(context, &project)?;
    let manifest = project.manifest()?.manifest;
    let source = project.installable(&manifest.id)?;
    let mut changes = vec![
        Change::AddLocal(source),
        Change::Enable(manifest.id.clone()),
    ];
    // What it builds on may be a mod of the same author, which no registry knows.
    let current = Instances::new(&context.home).open(instance).ok();
    for other in others::find(context, &manifest)? {
        let is_there = current
            .as_ref()
            .is_some_and(|current| current.find(&other.id).is_some());
        if manifest.dependencies.contains_key(&other.id) && !is_there {
            changes.extend(other.local.map(Change::AddLocal));
        }
    }
    player::apply_quietly(context, instance, &changes)?;
    player::launch(context, instance, start.no_start)
}

pub fn explain(code: &str) -> Outcome {
    let Some(code) = diagnostic::find(code) else {
        return Err(Failure::Usage(format!(
            "`{code}` is not a code of Patchbay, such as PB2002"
        )));
    };
    println!(
        "{} ({}): {}\n\n{}",
        code.id,
        code.severity.name(),
        code.title,
        code.explanation
    );
    Ok(())
}

pub fn info(file: &Path) -> Outcome {
    let package = Package::open(file, Task::quiet())?;
    let manifest = &package.manifest.manifest;
    println!("{} {}  ({})", manifest.name, manifest.version, manifest.id);
    println!("{}\n", manifest.description);
    let line = |name: &str, value: String| {
        if !value.is_empty() {
            println!("{name:<12}{value}");
        }
    };
    line("by", manifest.authors.join(", "));
    line("licence", manifest.license.clone().unwrap_or_default());
    line("website", manifest.website.clone().unwrap_or_default());
    line(
        "side",
        format!("{}: {}", manifest.side, manifest.side.description()),
    );
    for (name, list) in [
        ("needs", &manifest.dependencies),
        ("works with", &manifest.optional),
    ] {
        for (id, version) in list {
            line(name, format!("{id} {version}"));
        }
    }
    line("internet", manifest.hosts().join(", "));
    line("patchbay", manifest.game.patchbay.to_string());
    line("builds", manifest.game.builds.join(", "));
    line("size", size(package.size));
    line("sha256", package.sha256.clone());
    println!("\nFiles:");
    for path in package.files.keys() {
        println!("  {path}");
    }
    Ok(())
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_048_576 => format!("{} KiB", bytes.div_ceil(1024)),
        _ => format!("{:.1} MiB", bytes as f64 / 1_048_576.0),
    }
}

/// Types whose name fits are shown with everything in them if there are only a few, and methods
/// of other types if their name fits.
pub fn api(context: &Context, text: &str, all: bool) -> Outcome {
    let api = context.read_index(&context.find_game()?.build)?;
    let found = search(&api, text);
    if found.is_empty() {
        return Err(Failure::Message(format!(
            "the game has nothing with `{text}` in its name"
        )));
    }
    let shown = if all {
        found.len()
    } else {
        found.len().min(SHOWN)
    };
    for line in &found[..shown] {
        println!("{line}");
    }
    if shown < found.len() {
        println!(
            "\n{} more. Use a longer name, or --all",
            found.len() - shown
        );
    }
    Ok(())
}

/// Exact names first. Every entry may have several lines.
fn search(api: &GameApi, text: &str) -> Vec<String> {
    let wanted = text.to_lowercase();
    let mut types: Vec<(bool, String, TypeId)> = Vec::new();
    let mut methods: Vec<(bool, String)> = Vec::new();
    for id in 0..api.types.len() as TypeId {
        let ty = api.ty(id);
        let full_name = api.full_name(id);
        // Made by the compiler; nobody looks for them.
        if full_name.contains('<') {
            continue;
        }
        let name = api.text(ty.name);
        if full_name.to_lowercase().contains(&wanted) {
            let is_exact = name.eq_ignore_ascii_case(text) || full_name.eq_ignore_ascii_case(text);
            types.push((!is_exact, full_name, id));
            continue;
        }
        for method in &ty.methods {
            let name = api.text(method.name);
            if name.to_lowercase().contains(&wanted) {
                let line = format!("{full_name}\n    {}", describe(api, id, method));
                methods.push((!name.eq_ignore_ascii_case(text), line));
            }
        }
    }
    types.sort();
    methods.sort();
    let in_detail = types
        .iter()
        .filter(|(is_other, ..)| !is_other)
        .count()
        .max(1);
    let types = types.into_iter().enumerate().map(|(index, (_, name, id))| {
        let kind = match api.ty(id).kind {
            TypeKind::Class => "class",
            TypeKind::Struct => "struct",
            TypeKind::Enum => "enum",
            TypeKind::Interface => "interface",
            TypeKind::Delegate => "delegate",
        };
        let head = format!("{name}  ({kind})");
        if index < in_detail {
            format!("{head}{}", members(api, id))
        } else {
            head
        }
    });
    types
        .chain(methods.into_iter().map(|(_, line)| line))
        .collect()
}

fn members(api: &GameApi, id: TypeId) -> String {
    let ty = api.ty(id);
    let fields = ty
        .fields
        .iter()
        .filter(|field| !api.text(field.name).contains('<'))
        .map(|field| {
            let is_static = if field.is_static() && !field.is_literal() {
                "static "
            } else {
                ""
            };
            let name = api.text(field.name);
            format!(
                "\n    {is_static}{} {name}",
                api.display_sig(field.ty, Some(id), None)
            )
        });
    let methods = ty
        .methods
        .iter()
        .map(|method| format!("\n    {}", describe(api, id, method)));
    fields.chain(methods).collect()
}

/// With a remark if it cannot be patched.
fn describe(api: &GameApi, owner: TypeId, method: &MethodDef) -> String {
    let is_static = if method.is_static() { "static " } else { "" };
    let remark = match (method.rva, method.sharers) {
        (0, _) => format!(
            "   [no code to patch, see {}]",
            codes::PATCH_TARGET_NO_CODE.id
        ),
        (_, 0 | 1) => String::new(),
        (_, sharers) => {
            let code = codes::PATCH_TARGET_SHARED.id;
            format!(
                "   [cannot be patched: {} other methods have the same code, see {code}]",
                sharers - 1
            )
        }
    };
    format!("{is_static}{}{remark}", api.display_method(owner, method))
}
