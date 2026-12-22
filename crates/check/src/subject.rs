//! What is checked: a mod with its DLLs, and what they are checked against.

use patchbay_clr::{Assembly, Error, Pdb};
use patchbay_core::diagnostic::{Code, Diagnostic, codes};
use patchbay_core::files;
use patchbay_core::launch::Components;
use patchbay_core::manifest::ManifestFile;
use patchbay_core::package::Package;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// One DLL of a mod.
pub struct Dll {
    /// Path in the package, such as `FancyHighway.dll`.
    pub path: String,
    pub assembly: Assembly,
    /// Only a PDB that belongs to exactly this DLL.
    pub(crate) pdb: Option<Pdb>,
}

impl Dll {
    /// `pdb` is the content of the PDB next to the DLL. One inside the DLL is found by itself, and one
    /// of another build is ignored.
    pub fn parse(
        path: impl Into<String>,
        content: Vec<u8>,
        pdb: Option<Vec<u8>>,
    ) -> Result<Self, Diagnostic> {
        let path = path.into();
        let assembly = parse(&path, content, &codes::DLL_UNREADABLE)?;
        let id = assembly.pdb_id().ok().flatten();
        let pdb = pdb
            .and_then(|pdb| Pdb::parse(pdb).ok())
            .filter(|pdb| Some(pdb.id()) == id)
            .or_else(|| assembly.embedded_pdb().ok().flatten());
        Ok(Self {
            path,
            assembly,
            pdb,
        })
    }

    /// The name by which the runtime finds the DLL: that of the file, not of the assembly in it.
    pub(crate) fn file_name(&self) -> &str {
        let name = self.path.rsplit('/').next().unwrap_or(&self.path);
        name.strip_suffix(".dll").unwrap_or(name)
    }
}

fn parse(path: &str, content: Vec<u8>, code: &'static Code) -> Result<Assembly, Diagnostic> {
    Assembly::parse(content).map_err(|error| match error {
        Error::NotManaged => Diagnostic::new(
            &codes::PACKAGE_NATIVE_DLL,
            format!("`{path}` is not a .NET assembly"),
        ),
        error => Diagnostic::new(code, format!("`{path}` cannot be read: {error}"))
            .help("use the DLL as the C# compiler produced it"),
    })
}

/// A mod, ready to be checked.
pub struct Mod {
    pub manifest: ManifestFile,
    /// The main DLL first, then the libraries. Empty for mods that only contain content.
    pub dlls: Vec<Dll>,
    pub(crate) sources: Option<PathBuf>,
}

impl Mod {
    /// For DLLs from anywhere. They must be those the manifest names, in the same order.
    pub fn new(manifest: ManifestFile, dlls: Vec<Dll>) -> Self {
        Self {
            manifest,
            dlls,
            sources: None,
        }
    }

    /// Reads the DLLs the manifest names, and PDBs next to them. `folder` is an unpacked package, or
    /// the output folder of a build.
    pub fn from_folder(manifest: ManifestFile, folder: &Path) -> Result<Self, Vec<Diagnostic>> {
        let read = |path: &str| files::read(&folder.join(path));
        Self::read(manifest, &read)
    }

    pub fn from_package(package: &Package) -> Result<Self, Vec<Diagnostic>> {
        Self::read(package.manifest.clone(), &|path| package.read(path))
    }

    fn read(
        manifest: ManifestFile,
        read: &dyn Fn(&str) -> Result<Vec<u8>, Diagnostic>,
    ) -> Result<Self, Vec<Diagnostic>> {
        let mut problems = Vec::new();
        let mut dlls = Vec::new();
        for path in manifest.manifest.dlls() {
            let pdb = path
                .strip_suffix(".dll")
                .and_then(|path| read(&format!("{path}.pdb")).ok());
            match read(path).and_then(|content| Dll::parse(path, content, pdb)) {
                Ok(dll) => dlls.push(dll),
                Err(problem) => problems.push(problem),
            }
        }
        if problems.is_empty() {
            Ok(Self::new(manifest, dlls))
        } else {
            Err(problems)
        }
    }

    /// Lets messages show the author's code. Only files inside this folder are read, whatever the PDB
    /// names.
    pub fn with_sources(mut self, folder: impl Into<PathBuf>) -> Self {
        self.sources = Some(folder.into());
        self
    }
}

/// Patchbay's own assemblies, and which files of .NET it brings.
pub struct Platform {
    pub(crate) assemblies: Vec<Assembly>,
    /// Lower-case names without `.dll`.
    pub(crate) framework: BTreeSet<String>,
}

impl Platform {
    /// `assemblies` are the contents of `Patchbay.dll` and `Patchbay.Game.dll`, `framework` the names of
    /// the managed .NET files with or without `.dll`.
    pub fn new<'a>(
        assemblies: Vec<Vec<u8>>,
        framework: impl IntoIterator<Item = &'a str>,
    ) -> Result<Self, Diagnostic> {
        let assemblies = assemblies
            .into_iter()
            .map(|content| parse("Patchbay's own DLL", content, &codes::COMPONENTS_MISSING))
            .collect::<Result<_, _>>()?;
        let framework = framework
            .into_iter()
            .map(|name| {
                name.strip_suffix(".dll")
                    .unwrap_or(name)
                    .to_ascii_lowercase()
            })
            .collect();
        Ok(Self {
            assemblies,
            framework,
        })
    }

    pub fn read(components: &Components) -> Result<Self, Diagnostic> {
        // Also what no mod may use, to say why.
        let framework = components.framework(true)?;
        let assemblies = vec![
            files::read(&components.api())?,
            files::read(&components.game_api())?,
        ];
        Self::new(assemblies, framework.iter().map(String::as_str))
    }
}
