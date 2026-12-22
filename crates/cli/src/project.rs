//! The folder of a mod: a C# project, or a finished mod without one.

use crate::context::{Context, Installed, absolute};
use crate::others;
use crate::output::{Failure, Outcome, with_progress};
use patchbay_check::{Checked, Context as CheckContext, Mod, check_mod};
use patchbay_core::diagnostic::{Diagnostic, codes};
use patchbay_core::files::{self, WorkFolder};
use patchbay_core::package::{EXTENSION, Package, PackageSource};
use patchbay_core::{Manifest, ManifestFile, ModId, Task};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Written by [`Project::connect`] and never committed.
const LOCAL_PROPS: &str = "Patchbay.Local.props";
/// Goes into the package as it is, with its name.
const CONTENT: &str = "content";
/// Shipped if they are there, because most licences ask for it.
const LICENCES: [&str; 3] = ["LICENSE", "LICENSE.txt", "LICENSE.md"];

pub struct Project {
    pub folder: PathBuf,
    /// Nothing to compile if there is none.
    pub csproj: Option<PathBuf>,
}

impl Project {
    pub fn open(folder: &Path) -> Outcome<Self> {
        let folder = absolute(folder)?;
        if !folder.is_dir() {
            return Err(Failure::Message(format!(
                "there is no folder {}",
                folder.display()
            )));
        }
        let entries =
            fs::read_dir(&folder).map_err(|error| files::access_error("read", &folder, &error))?;
        let mut projects = entries.flatten().map(|entry| entry.path()).filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "csproj")
        });
        let csproj = projects.next();
        if projects.next().is_some() {
            return Err(Failure::Message(format!(
                "{} contains several .csproj files. Give every project its own folder",
                folder.display()
            )));
        }
        Ok(Self { folder, csproj })
    }

    pub fn manifest(&self) -> Outcome<ManifestFile> {
        Ok(ManifestFile::read(&self.folder)?)
    }

    /// Where the DLLs are.
    fn output(&self) -> PathBuf {
        if self.csproj.is_some() {
            self.folder.join("bin")
        } else {
            self.folder.clone()
        }
    }

    pub fn default_package(&self, manifest: &Manifest) -> PathBuf {
        let name = format!("{}-{}.{EXTENSION}", manifest.id, manifest.version);
        // Not into a folder that is packed as a whole, or the next package would contain this one.
        let beside = self.folder.parent().unwrap_or(&self.folder);
        if self.csproj.is_some() {
            self.output().join(name)
        } else {
            beside.join(name)
        }
    }

    /// What `patchbay run` installs. The package in `bin` stays as it is, because others may have it
    /// already.
    pub fn installable(&self, id: &ModId) -> Outcome<PathBuf> {
        if self.csproj.is_none() {
            return Ok(self.folder.clone());
        }
        let file = self.folder.join("obj").join(format!("{id}.{EXTENSION}"));
        with_progress(|task| {
            self.package_source()?
                .write(&file, task)
                .map_err(Failure::from)
        })?;
        Ok(file)
    }

    /// A source that was changed after the mod was compiled.
    pub fn changed_source(&self) -> Option<PathBuf> {
        self.csproj.as_ref()?;
        let dll = self
            .output()
            .join(self.manifest().ok()?.manifest.code?.main);
        let compiled = fs::metadata(dll).and_then(|dll| dll.modified()).ok()?;
        newest_source(&self.folder)
            .filter(|(changed, _)| *changed > compiled)
            .map(|(_, path)| path)
    }

    /// Tells the project where Patchbay and the bindings of the game are on this computer.
    pub fn connect(&self, context: &Context, installed: &Installed) -> Outcome {
        let program = std::env::current_exe()
            .map_err(|error| Failure::Message(format!("Windows hides this program: {error}")))?;
        let values = [
            ("PatchbaySdk", format!("{}\\", context.sdk()?.display())),
            ("PatchbayHome", context.home.folder().display().to_string()),
            ("PatchbayGame", installed.game.folder.display().to_string()),
            ("PatchbayBuild", installed.build.clone()),
            (
                "PatchbayBindings",
                context
                    .home
                    .bindings(&installed.build)
                    .display()
                    .to_string(),
            ),
            ("PatchbayCli", program.display().to_string()),
        ];
        let values: String = values
            .iter()
            .map(|(name, value)| format!("    <{name}>{}</{name}>\n", escape(value)))
            .collect();
        let text = format!(
            "<Project>\n  <!-- Written by `patchbay build` for this computer. Do not commit it. -->\n  \
             <PropertyGroup>\n{values}  </PropertyGroup>\n  \
             <Import Project=\"$(PatchbaySdk)Patchbay.Sdk.props\" />\n</Project>\n"
        );
        let path = self.folder.join(LOCAL_PROPS);
        // A new date would make every build start from the beginning.
        if fs::read(&path).is_ok_and(|current| current == text.as_bytes()) {
            return Ok(());
        }
        Ok(files::write_atomic(&path, text.as_bytes())?)
    }

    /// The files for players. From a C# project only what belongs to the mod is taken; sources and
    /// everything the compiler leaves behind stay here.
    pub fn package_source(&self) -> Outcome<PackageSource> {
        if self.csproj.is_none() {
            return Ok(PackageSource::from_folder(&self.folder)?);
        }
        let manifest = self.manifest()?;
        let names = manifest.manifest.clone();
        let mut source = PackageSource::new(manifest);
        let mut add = |path: &str, folder: &Path| {
            let file = folder.join(path);
            if file.is_file() {
                source.add_file(path, file);
            }
        };
        for path in [names.icon.as_str(), names.readme.as_str()]
            .into_iter()
            .chain(LICENCES)
        {
            add(path, &self.folder);
        }
        for path in names.dlls() {
            add(path, &self.output());
        }
        let content = self.folder.join(CONTENT);
        if content.is_dir() {
            source.add_folder(&format!("{CONTENT}/"), &content)?;
        }
        Ok(source)
    }

    /// Everything that is wrong with the mod, including what would keep it from being packed.
    pub fn check(&self, context: &Context, build: &str) -> Outcome<Vec<Diagnostic>> {
        let manifest = self.manifest()?;
        let mut problems = Vec::new();
        if let Some(code) = &manifest.manifest.code {
            if !self.output().join(&code.main).is_file() {
                let problem = Diagnostic::new(
                    &codes::PACKAGE_MISSING_FILE,
                    format!("there is no {} in {}", code.main, self.output().display()),
                )
                .help("run `patchbay build`; the name must be that of the .csproj file");
                return Ok(vec![manifest.locate(problem, "code", "main", None)]);
            }
            let subject = Mod::from_folder(manifest, &self.output())?.with_sources(&self.folder);
            problems = examine(context, build, &subject)?.diagnostics;
        }
        // The rules for packages are part of writing one.
        let work = WorkFolder::new(&std::env::temp_dir())?;
        let packed = self
            .package_source()?
            .write(&work.path().join("package"), Task::quiet());
        problems.extend(packed.err().unwrap_or_default());
        Ok(problems)
    }
}

fn newest_source(folder: &Path) -> Option<(SystemTime, PathBuf)> {
    let entries = fs::read_dir(folder).ok()?.flatten();
    let sources = entries.filter_map(|entry| {
        let (path, name) = (entry.path(), entry.file_name());
        if entry.file_type().ok()?.is_dir() {
            // The compiler writes into these.
            return if name == "bin" || name == "obj" {
                None
            } else {
                newest_source(&path)
            };
        }
        let is_source = path
            .extension()
            .is_some_and(|kind| kind == "cs" || kind == "csproj");
        is_source
            .then(|| entry.metadata()?.modified())
            .and_then(Result::ok)
            .map(|time| (time, path))
    });
    sources.max()
}

/// Compares a mod with a build of the game and with the installed mods it builds on.
pub fn examine(context: &Context, build: &str, subject: &Mod) -> Outcome<Checked> {
    context.components()?;
    let (game, platform) = context.surroundings(build)?;
    let manifest = &subject.manifest.manifest;
    let installed = others::find(context, manifest)?;
    let others: Vec<Mod> = installed
        .iter()
        .filter_map(|other| other.read(context))
        .collect();
    let others: Vec<&Mod> = others.iter().collect();
    let around = CheckContext {
        others: &others,
        ..CheckContext::new(game, platform)
    };
    let mut checked = check_mod(subject, &around);

    let is_there = |id: &ModId| others.iter().any(|other| other.manifest.manifest.id == *id);
    let named = manifest.dependencies.iter().chain(&manifest.optional);
    let missing: Vec<String> = named
        .filter(|(id, _)| !is_there(id))
        .map(|(id, version)| {
            format!(
                "`{id}` {version} is not installed: run `patchbay install {id}`, or name its \
                 .patchbay file there"
            )
        })
        .collect();
    // The check only knows what is there. This is the more likely reason, so it comes first.
    for problem in checked
        .diagnostics
        .iter_mut()
        .filter(|p| p.code == &codes::REFERENCE_MISSING)
    {
        problem.help.splice(0..0, missing.iter().cloned());
    }
    Ok(checked)
}

/// A `.patchbay` file, or a folder with the same contents.
pub fn read_mod(path: &Path) -> Outcome<Mod> {
    if path.is_dir() {
        return Ok(Mod::from_folder(ManifestFile::read(path)?, path)?);
    }
    Ok(Mod::from_package(&Package::open(path, Task::quiet())?)?)
}

pub fn check_file(context: &Context, build: &str, file: &Path) -> Outcome<Vec<Diagnostic>> {
    let subject = read_mod(file)?;
    if subject.dlls.is_empty() {
        return Ok(Vec::new());
    }
    Ok(examine(context, build, &subject)?.diagnostics)
}

/// For text in XML, and for MSBuild, where `%`, `$` and `;` mean something.
fn escape(value: &str) -> String {
    let mut text = String::new();
    for letter in value.chars() {
        match letter {
            '&' => text += "&amp;",
            '<' => text += "&lt;",
            '>' => text += "&gt;",
            '%' | '$' | '@' | '\'' | ';' | '*' | '?' => text += &format!("%{:02X}", letter as u32),
            _ => text.push(letter),
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unusual_folder_names_survive_msbuild() {
        assert_eq!(
            escape(r"C:\Mods & more\100% (x)"),
            r"C:\Mods &amp; more\100%25 (x)"
        );
        assert_eq!(escape("a;$(b)"), "a%3B%24(b)");
    }

    #[test]
    fn only_what_belongs_to_the_mod_is_packed() {
        let folder = tempfile::tempdir().unwrap();
        let write = |path: &str, content: &[u8]| {
            let path = folder.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        };
        write("Glow.csproj", b"<Project/>");
        write(
            "patchbay.toml",
            include_bytes!("../../../examples/HighwayColors/patchbay.toml"),
        );
        write(
            "icon.png",
            include_bytes!("../../../sdk/templates/mod/icon.png"),
        );
        write("README.md", b"# Glow");
        write("LICENSE", b"MIT");
        write("Secret.cs", b"// not for players");
        write("content/songs/tips.txt", b"tip");
        write("bin/HighwayColors.dll", &managed_dll());
        write("bin/Other.dll", b"left behind");
        write("obj/x.json", b"{}");

        let project = Project::open(folder.path()).unwrap_or_else(|_| panic!("it is a project"));
        let source = project
            .package_source()
            .unwrap_or_else(|_| panic!("everything is there"));
        let output = folder.path().join("out.patchbay");
        let package = source.write(&output, Task::quiet()).unwrap();
        let files: Vec<_> = package.files.keys().map(String::as_str).collect();
        let expected = [
            "HighwayColors.dll",
            "LICENSE",
            "README.md",
            "content/songs/tips.txt",
            "icon.png",
            "patchbay.toml",
        ];
        assert_eq!(files, expected);
    }

    /// Just enough to pass for a .NET file.
    fn managed_dll() -> Vec<u8> {
        let mut dll = vec![0; 0x200];
        dll[..2].copy_from_slice(b"MZ");
        dll[0x3c] = 0x80;
        dll[0x80..0x84].copy_from_slice(b"PE\0\0");
        let optional = 0x80 + 24;
        dll[optional..optional + 2].copy_from_slice(&0x20bu16.to_le_bytes());
        dll[optional + 108] = 16;
        dll[optional + 112 + 14 * 8 + 1] = 0x20;
        dll
    }
}
