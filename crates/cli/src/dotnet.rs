//! Finding a .NET SDK and compiling with it.

use crate::context::Context;
use crate::output::{Failure, Outcome};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Mods run on this version of .NET.
const MAJOR: u32 = 10;

/// The SDK in the Patchbay folder, one that belongs to the project, or an installed one.
pub fn find_sdk(context: &Context, project: &Path) -> Option<PathBuf> {
    let private = context.home.folder().join("dotnet");
    let beside = project.ancestors().map(|folder| folder.join(".dotnet"));
    let path = std::env::var_os("PATH").unwrap_or_default();
    let on_path: Vec<PathBuf> = std::env::split_paths(&path).collect();
    let installed =
        std::env::var_os("ProgramFiles").map(|folder| PathBuf::from(folder).join("dotnet"));
    std::iter::once(private)
        .chain(beside)
        .chain(on_path)
        .chain(installed)
        .map(|folder| folder.join("dotnet.exe"))
        .find(|program| program.is_file() && has_sdk(program, project))
}

/// `dotnet.exe` alone may only be able to run programs.
fn has_sdk(program: &Path, project: &Path) -> bool {
    let output = command(program, project).arg("--list-sdks").output();
    output.is_ok_and(|output| {
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| line.split('.').next()?.parse::<u32>().ok())
            .any(|major| major >= MAJOR)
    })
}

fn command(program: &Path, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(folder)
        .env("DOTNET_NOLOGO", "1")
        // Patchbay sends nothing about its users to anybody, so its tools do not either.
        .env("DOTNET_CLI_TELEMETRY_OPTOUT", "1")
        // Otherwise the first start puts a certificate for web servers into the user's Windows.
        .env("DOTNET_GENERATE_ASPNET_CERTIFICATE", "false");
    command
}

/// Compiles the project. Its messages go straight to the terminal.
pub fn build(context: &Context, csproj: &Path) -> Outcome {
    let folder = csproj.parent().unwrap_or(csproj);
    let program = find_sdk(context, folder).ok_or_else(|| {
        Failure::Message(format!(
            "there is no .NET SDK {MAJOR} on this computer. Install it from \
             https://dotnet.microsoft.com/download/dotnet/{MAJOR}.0, or unpack its zip file into {}",
            context.home.folder().join("dotnet").display()
        ))
    })?;
    let status = command(&program, folder)
        // Like `dotnet build`, which insists on a summary.
        .args(["msbuild", "-restore", "-nologo", "-verbosity:quiet"])
        .arg("-consoleLoggerParameters:NoSummary")
        // The check that follows shows the same problems with an explanation.
        .args([
            "-property:Configuration=Release",
            "-property:PatchbayCheck=false",
        ])
        .arg(csproj)
        .status()
        .map_err(|error| {
            Failure::Message(format!("cannot start {}: {error}", program.display()))
        })?;
    if status.success() {
        Ok(())
    } else {
        Err(Failure::Message("the mod could not be compiled".into()))
    }
}
