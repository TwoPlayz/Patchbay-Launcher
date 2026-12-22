//! Compiles C# with the SDK in `.dotnet`.

// Every test is a crate of its own, and none of them uses all of this.
#![allow(dead_code)]

use super::game::{self, Age};
use patchbay_check::{Dll, Game, Platform};
use patchbay_core::ManifestFile;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

/// Everything the fixtures need, made once.
pub static WORLD: LazyLock<World> = LazyLock::new(World::new);

pub struct World {
    pub game: Game,
    pub platform: Platform,
    /// Bindings of the old build and the API of Patchbay.
    references: Vec<PathBuf>,
    folder: PathBuf,
}

pub fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
}

pub fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

/// The only entry of a folder, whatever version it is named after.
pub fn only_folder(parent: PathBuf) -> PathBuf {
    let message = format!("the .NET SDK is missing in {}", parent.display());
    fs::read_dir(&parent)
        .expect(&message)
        .next()
        .expect(&message)
        .unwrap()
        .path()
}

/// Returns what it printed if it failed.
fn run(arguments: &[String]) -> Result<(), String> {
    let output = Command::new(repository().join(".dotnet/dotnet.exe"))
        .args(arguments)
        .envs([
            ("DOTNET_NOLOGO", "1"),
            ("DOTNET_CLI_TELEMETRY_OPTOUT", "1"),
            ("DOTNET_GENERATE_ASPNET_CERTIFICATE", "false"),
        ])
        .output()
        .expect("the .NET SDK in .dotnet");
    if output.status.success() {
        return Ok(());
    }
    Err([output.stdout, output.stderr]
        .map(|text| String::from_utf8_lossy(&text).into_owned())
        .concat())
}

/// `Patchbay.dll`, built from its sources.
pub fn build_patchbay(folder: &Path) -> PathBuf {
    let project = repository().join("managed/Patchbay/Patchbay.csproj");
    let options = [
        "build",
        project.to_str().unwrap(),
        "-c",
        "Release",
        "--artifacts-path",
        folder.to_str().unwrap(),
    ];
    run(&options.map(str::to_owned))
        .unwrap_or_else(|problem| panic!("Patchbay.dll cannot be built:\n{problem}"));
    folder.join("bin/Patchbay/release/Patchbay.dll")
}

/// Names of the assemblies .NET has at run time.
pub fn framework_names() -> Vec<String> {
    let runtime = only_folder(repository().join(".dotnet/shared/Microsoft.NETCore.App"));
    let names = fs::read_dir(runtime)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap());
    // The others are native.
    let starts = ["System.", "Microsoft.", "mscorlib.", "netstandard."];
    names
        .filter(|name| name.ends_with(".dll") && starts.iter().any(|start| name.starts_with(start)))
        .collect()
}

impl World {
    fn new() -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("fixtures");
        fs::create_dir_all(&folder).unwrap();
        let patchbay = build_patchbay(&folder);
        let bindings = folder.join("StageTour.dll");
        fs::write(
            &bindings,
            patchbay_bindgen::generate(&game::api(Age::Old))
                .unwrap()
                .dll,
        )
        .unwrap();
        let framework = framework_names();
        let platform = Platform::new(
            vec![fs::read(&patchbay).unwrap()],
            framework.iter().map(String::as_str),
        )
        .unwrap();
        let game = Game::new(game::api(Age::New)).unwrap();
        Self {
            game,
            platform,
            references: vec![bindings, patchbay],
            folder,
        }
    }

    pub fn compiler(&self) -> Compiler<'_> {
        Compiler {
            references: self.references.clone(),
            folder: &self.folder,
            options: Vec::new(),
        }
    }
}

pub struct Compiler<'a> {
    pub references: Vec<PathBuf>,
    pub folder: &'a Path,
    pub options: Vec<String>,
}

impl Compiler<'_> {
    /// Compiles source files into `<name>.dll` with a PDB next to it, and returns its path. `kind`
    /// keeps results of the same name apart, as does a path in front of the name.
    pub fn compile(&self, name: &str, kind: &str, sources: &[PathBuf]) -> PathBuf {
        let sdk = only_folder(repository().join(".dotnet/sdk"));
        let pack = only_folder(repository().join(".dotnet/packs/Microsoft.NETCore.App.Ref"));
        let folder = self.folder.join(kind).join(name);
        fs::create_dir_all(&folder).unwrap();
        let name = name.rsplit('/').next().unwrap_or(name);
        let output = folder.join(format!("{name}.dll"));
        let mut arguments: Vec<String> = vec![
            "/nostdlib".into(),
            "/nologo".into(),
            "/target:library".into(),
            "/debug:portable".into(),
            "/langversion:latest".into(),
            "/nullable:enable".into(),
            // Unused variables are the point of some fixtures.
            "/warn:0".into(),
            format!("/out:\"{}\"", output.display()),
        ];
        for entry in fs::read_dir(pack.join("ref/net10.0")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|extension| extension == "dll") {
                arguments.push(format!("/reference:\"{}\"", path.display()));
            }
        }
        arguments.extend(
            self.references
                .iter()
                .map(|path| format!("/reference:\"{}\"", path.display())),
        );
        arguments.extend(self.options.iter().cloned());
        arguments.extend(sources.iter().map(|path| format!("\"{}\"", path.display())));
        let response = folder.join("csc.rsp");
        fs::write(&response, arguments.join("\n")).unwrap();
        let compiler = sdk
            .join("Roslyn/bincore/csc.dll")
            .to_str()
            .unwrap()
            .to_owned();
        run(&[
            compiler,
            "/noconfig".to_owned(),
            format!("@{}", response.display()),
        ])
        .unwrap_or_else(|problem| panic!("{name} cannot be compiled:\n{problem}"));
        output
    }
}

pub fn load(dll: &Path) -> Dll {
    let name = dll.file_name().unwrap().to_str().unwrap();
    Dll::parse(
        name,
        fs::read(dll).unwrap(),
        fs::read(dll.with_extension("pdb")).ok(),
    )
    .unwrap()
}

/// A manifest for DLLs, with additional keys for `[mod]` and `[code]`.
pub fn manifest(id: &str, dlls: &[&str], mod_keys: &str, code_keys: &str) -> ManifestFile {
    let libraries: Vec<String> = dlls[1..].iter().map(|name| format!("\"{name}\"")).collect();
    let text = format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\nversion = \"1.0.0\"\ndescription = \"A fixture\"\n\
         authors = [\"Tester\"]\nicon = \"icon.png\"\nreadme = \"README.md\"\n{mod_keys}\n\n[code]\nmain = \"{}\"\nlibraries = [{}]\n{code_keys}\n\n[game]\npatchbay = \">=0.1, <0.2\"\n",
        dlls[0],
        libraries.join(", "),
    );
    ManifestFile::parse(&text, "patchbay.toml")
        .unwrap_or_else(|problems| panic!("{:?}\n{text}", problems[0].message))
}
