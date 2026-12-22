//! `version.dll`: the only file Patchbay places next to `StageTour.exe`.
//!
//! Windows picks it up because `UnityPlayer.dll` imports `version.dll` and the game folder is
//! searched before System32. Every genuine `version.dll` call is passed on to the system copy
//! (see [`forward`]), so programs that share the folder keep working.
//!
//! Started without `--patchbay=<instance>` it does nothing else at all: a normal Steam launch is an
//! unmodified game. With the argument it waits until Unity looks up `il2cpp_init`, lets the real
//! function run, and then starts the loader on Unity's main thread, before any game code runs.
//!
//! This DLL is deliberately tiny. Everything that changes between releases lives in
//! `patchbay_loader.dll`, which is found through the instance's launch file and never sits in the
//! game folder.
#![cfg(windows)]

mod forward;
mod iat;
mod launch;
mod start;

use core::ffi::c_void;
use windows_sys::Win32::Foundation::{HMODULE, TRUE};
use windows_sys::Win32::System::LibraryLoader::DisableThreadLibraryCalls;
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_sys::core::BOOL;

/// Runs under the loader lock, so it only inspects the command line and patches one import slot.
/// Reading files and loading the loader happens later, from the `il2cpp_init` wrapper.
#[unsafe(no_mangle)]
unsafe extern "system" fn DllMain(module: HMODULE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        unsafe { DisableThreadLibraryCalls(module) };
        // A panic must not unwind into the Windows loader; failing to hook just means "vanilla".
        let _ = std::panic::catch_unwind(start::attach);
    }
    TRUE
}
