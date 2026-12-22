//! Compares both directions with the real .NET. Needs the SDK in `.dotnet` and takes a while, so it
//! only runs when asked: `cargo test -p patchbay-clr --test dotnet -- --ignored --nocapture`.

#[path = "support/dump.rs"]
mod dump;
#[path = "support/sample.rs"]
mod sample;

use patchbay_clr::{Assembly, Error, Pdb};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
}

fn dotnet(arguments: &[&str]) -> String {
    let output = Command::new(repository().join(".dotnet/dotnet.exe"))
        .args(arguments)
        .envs([
            ("DOTNET_NOLOGO", "1"),
            ("DOTNET_CLI_TELEMETRY_OPTOUT", "1"),
            ("DOTNET_GENERATE_ASPNET_CERTIFICATE", "false"),
        ])
        .output()
        .expect("the SDK in .dotnet");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "dotnet {arguments:?} failed:\n{text}{error}"
    );
    text
}

/// Builds one project outside the source tree and returns the folder with its output. Tests run at the same
/// time, so each has an output of its own.
fn build(test: &str, project: &str, options: &[&str]) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/dotnet/{project}"));
    let artifacts = Path::new(env!("CARGO_TARGET_TMPDIR")).join(test);
    let mut arguments = vec![
        "build",
        source.to_str().unwrap(),
        "-c",
        "Release",
        "--artifacts-path",
    ];
    arguments.push(artifacts.to_str().unwrap());
    arguments.extend(options);
    dotnet(&arguments);
    artifacts.join(format!("bin/{project}/release"))
}

#[test]
#[ignore = "needs the .NET SDK"]
fn the_runtime_and_the_compiler_accept_what_we_write() {
    let interop = build("write", "Interop", &[]);
    let started = Instant::now();
    let large = sample::large(25_000, 10);
    println!(
        "wrote 25000 types, 250000 methods, {} bytes in {:?}",
        large.len(),
        started.elapsed()
    );
    let sample_path = interop.join("Sample.dll");
    std::fs::write(&sample_path, sample::small()).unwrap();
    std::fs::write(interop.join("Large.dll"), large).unwrap();

    let harness = build("write", "Harness", &[]).join("Harness.dll");
    let files = [sample_path.clone(), interop.join("Large.dll")];
    let mut arguments = vec![harness.to_str().unwrap(), "load"];
    arguments.extend(files.iter().map(|file| file.to_str().unwrap()));
    let report = dotnet(&arguments);
    print!("{report}");
    assert!(report.contains("Large.dll: 25000 types"), "{report}");
    assert!(report.contains("250000 methods compiled"), "{report}");

    // Without this, an unchanged project would keep the copy of an older `Sample.dll`.
    let consumer = build(
        "write",
        "Consumer",
        &[
            &format!("-p:Sample={}", sample_path.display()),
            "--no-incremental",
        ],
    );
    let report = dotnet(&[consumer.join("Consumer.dll").to_str().unwrap()]);
    assert_eq!(report.trim(), "consumer ok");
}

/// Everything we read must be exactly what `System.Reflection.Metadata` reads. Further folders with
/// DLLs can be named in `PATCHBAY_CLR_DLLS`, separated by `;`.
#[test]
#[ignore = "needs the .NET SDK"]
fn we_read_the_same_as_dotnet() {
    let interop = build("read", "Interop", &[]);
    std::fs::write(interop.join("Sample.dll"), sample::small()).unwrap();
    std::fs::write(interop.join("Large.dll"), sample::large(25_000, 10)).unwrap();
    let harness = build("read", "Harness", &[]);
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut folders = vec![interop, harness.clone(), fixtures];
    folders.push(repository().join(".dotnet/sdk/10.0.405/Roslyn/bincore"));
    let shared = repository().join(".dotnet/shared");
    for framework in std::fs::read_dir(shared).unwrap() {
        folders.extend(
            std::fs::read_dir(framework.unwrap().path())
                .unwrap()
                .map(|entry| entry.unwrap().path()),
        );
    }
    folders.extend(
        std::env::var_os("PATCHBAY_CLR_DLLS")
            .iter()
            .flat_map(std::env::split_paths),
    );

    let mut files: Vec<PathBuf> = folders
        .iter()
        .flat_map(|folder| {
            std::fs::read_dir(folder)
                .unwrap()
                .map(|entry| entry.unwrap().path())
        })
        .filter(|path| path.extension().is_some_and(|extension| extension == "dll"))
        .collect();
    files.sort();
    let output = Path::new(env!("CARGO_TARGET_TMPDIR")).join("dumps");
    let _ = std::fs::remove_dir_all(&output);
    std::fs::create_dir_all(&output).unwrap();
    let list = output.join("list.txt");
    let names: Vec<_> = files
        .iter()
        .map(|file| file.display().to_string())
        .collect();
    std::fs::write(&list, names.join("\n")).unwrap();
    let harness = harness.join("Harness.dll");
    dotnet(&[
        harness.to_str().unwrap(),
        "dump",
        list.to_str().unwrap(),
        output.to_str().unwrap(),
    ]);

    let (mut managed, mut native, mut lines, mut failures) = (0, 0, 0, Vec::new());
    for (index, file) in files.iter().enumerate() {
        let expected = std::fs::read_to_string(output.join(format!("{index}.net.txt"))).unwrap();
        let ours = match Assembly::parse(std::fs::read(file).unwrap()) {
            Ok(assembly) => {
                managed += 1;
                let separate = std::fs::read(file.with_extension("pdb")).ok();
                let pdb = match separate.map(Pdb::parse).transpose().unwrap() {
                    None => assembly.embedded_pdb().unwrap(),
                    separate => separate,
                };
                if let Some(pdb) = &pdb {
                    assert_eq!(
                        Some(pdb.id()),
                        assembly.pdb_id().unwrap(),
                        "{}",
                        file.display()
                    );
                }
                dump::dump(&assembly, pdb.as_ref())
            }
            Err(Error::NotManaged) => {
                native += 1;
                String::new()
            }
            Err(error) => {
                failures.push(format!("{}: {error}", file.display()));
                continue;
            }
        };
        std::fs::write(output.join(format!("{index}.ours.txt")), &ours).unwrap();
        lines += ours.lines().count();
        if ours != expected {
            let pair = ours
                .lines()
                .chain([""])
                .zip(expected.lines().chain([""]))
                .find(|(a, b)| a != b);
            failures.push(format!("{} ({index}):\n  ours {:?}", file.display(), pair));
        }
    }
    println!("{managed} assemblies and {native} native DLLs, {lines} lines compared");
    assert!(
        failures.is_empty(),
        "{} of {} differ:\n{}",
        failures.len(),
        files.len(),
        failures.join("\n")
    );
}
