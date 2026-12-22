//! `patchbay_loader.dll`: the in-game half of Patchbay.
//!
//! `version.dll` (the bootstrap) loads this library on Unity's main thread as soon as IL2CPP is
//! ready and before any game code has run. It reads the launch plan, starts .NET inside the game
//! and hands control to `Patchbay.Runtime`, which loads the mods.
//!
//! Whatever goes wrong here ends in the log and an error code. The game then simply runs without
//! mods; a broken installation must never keep somebody from playing.
//!
//! A plan can also ask for an index of the game instead ([`index`]). Then the process ends here.
#![cfg(windows)]

mod clr;
mod generic_code;
mod host;
mod il2cpp;
mod index;
mod log;

use core::ffi::c_void;
use patchbay_plan::{CodeFile, Mode, Plan, Play};
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

/// Version of the handshake with `version.dll`.
const BOOTSTRAP_ABI: u32 = 1;

/// Mirrors the structure in the bootstrap crate. New fields are only added at the end.
#[repr(C)]
pub struct BootstrapInfo {
    size: u32,
    abi: u32,
    game_assembly: *mut c_void,
    plan: *const u16,
}

const OK: u32 = 0;
const WRONG_BOOTSTRAP: u32 = 1;
const BAD_PLAN: u32 = 2;
const FAILED: u32 = 3;
const PANICKED: u32 = 4;

/// Entry point, called once by the bootstrap.
///
/// # Safety
/// `info` must point at a valid [`BootstrapInfo`], and the caller must be on the thread that just
/// initialised IL2CPP.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn patchbay_loader_start(info: *const BootstrapInfo) -> u32 {
    let info = unsafe { &*info };
    if info.abi != BOOTSTRAP_ABI || (info.size as usize) < size_of::<BootstrapInfo>() {
        return WRONG_BOOTSTRAP;
    }
    let plan_path = unsafe { path_from_wide(info.plan) };
    let game_assembly = info.game_assembly;
    std::panic::catch_unwind(move || {
        let plan = match Plan::read(&plan_path) {
            Ok(plan) => plan,
            Err(_) => return BAD_PLAN,
        };
        log::open(&plan.log);
        log::catch_panics();
        log::info(&format!(
            "Patchbay {} starting instance \"{}\"",
            env!("CARGO_PKG_VERSION"),
            plan.instance
        ));
        match run(&plan, game_assembly) {
            Ok(()) => OK,
            Err(problem) => {
                log::error(&format!("{problem}. The game continues without mods."));
                FAILED
            }
        }
    })
    .unwrap_or(PANICKED)
}

fn run(plan: &Plan, game_assembly: *mut c_void) -> Result<(), String> {
    match &plan.mode {
        Mode::Index { output } => index::run(output, game_assembly),
        Mode::Play(play) => start_play(plan, play, game_assembly),
    }
}

fn start_play(plan: &Plan, play: &Play, game_assembly: *mut c_void) -> Result<(), String> {
    verify_files(play)?;
    let mut trusted: Vec<PathBuf> = play
        .framework
        .iter()
        .map(|name| play.dotnet.join(name))
        .collect();
    trusted.push(play.runtime.path.clone());
    trusted.extend(play.shared.iter().map(|file| file.path.clone()));
    let runtime = clr::Runtime::start(&play.dotnet, &trusted)?;
    host::start(&runtime, plan, game_assembly)
}

/// Refuses to run a file that is not the one the launcher checked.
fn verify_files(play: &Play) -> Result<(), String> {
    let mods = play.mods.iter().filter_map(|entry| entry.code.as_ref());
    let files = std::iter::once(&play.runtime)
        .chain(&play.shared)
        .chain(mods.flat_map(|code| std::iter::once(&code.main).chain(&code.libraries)));
    files.into_iter().try_for_each(verify_file)
}

fn verify_file(file: &CodeFile) -> Result<(), String> {
    let content = std::fs::read(&file.path)
        .map_err(|error| format!("cannot read {}: {error}", file.path.display()))?;
    if sha256(&content) == file.sha256 {
        Ok(())
    } else {
        Err(format!(
            "{} was changed after the launcher checked it",
            file.path.display()
        ))
    }
}

/// Lower-case hexadecimal, as in plans and indexes.
fn sha256(content: &[u8]) -> String {
    Sha256::digest(content)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// # Safety
/// `text` must be a nul-terminated UTF-16 string.
unsafe fn path_from_wide(text: *const u16) -> PathBuf {
    let mut len = 0;
    unsafe {
        while *text.add(len) != 0 {
            len += 1;
        }
        OsString::from_wide(core::slice::from_raw_parts(text, len)).into()
    }
}
