//! Hooks Unity's lookup of `il2cpp_init` and starts the loader right after it has run.

use crate::{iat, launch};
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicPtr, Ordering};
use std::io::Write;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Once, OnceLock};
use windows_sys::Win32::Foundation::{FARPROC, GetLastError, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleW, GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
    LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows_sys::w;

/// Version of the handshake between this DLL and `patchbay_loader.dll`.
const ABI: u32 = 1;

/// Passed to `patchbay_loader_start`. Only ever extended at the end; `size` tells the loader which
/// fields exist.
#[repr(C)]
struct BootstrapInfo {
    size: u32,
    abi: u32,
    /// Module handle of `GameAssembly.dll`.
    game_assembly: *mut c_void,
    /// Nul-terminated UTF-16 path of the instance's plan.
    plan: *const u16,
}

type LoaderStart = unsafe extern "system" fn(*const BootstrapInfo) -> u32;
type Il2CppInit = unsafe extern "C" fn(*const c_char) -> i32;
type Il2CppInitUtf16 = unsafe extern "C" fn(*const u16) -> i32;

static INSTANCE: OnceLock<String> = OnceLock::new();
static GAME_ASSEMBLY: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_INIT: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static REAL_INIT_UTF16: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());

/// Called from `DllMain`.
pub fn attach() {
    let Some(instance) = launch::instance_argument(std::env::args_os()) else {
        return;
    };
    // Helper programs in the game folder (crash handlers) load this DLL too, but never Unity.
    let unity = unsafe { GetModuleHandleW(w!("UnityPlayer.dll")) };
    if unity.is_null() {
        return;
    }
    let _ = INSTANCE.set(instance);
    let hook = hooked_get_proc_address as *const c_void;
    if let Err(problem) = unsafe { iat::replace(unity, "KERNEL32.dll", "GetProcAddress", hook) } {
        log(&format!(
            "cannot hook UnityPlayer.dll: {problem}; the game runs without mods"
        ));
    }
}

/// Stands in for `GetProcAddress` inside `UnityPlayer.dll` only.
unsafe extern "system" fn hooked_get_proc_address(module: HMODULE, name: *const u8) -> FARPROC {
    let found = unsafe { GetProcAddress(module, name) };
    let Some(real) = found else { return found };
    // Values below 64K are ordinals, not string pointers.
    if (name as usize) >> 16 == 0 {
        return found;
    }
    let (slot, wrapper) = match unsafe { CStr::from_ptr(name.cast()) }.to_bytes() {
        b"il2cpp_init" => (&REAL_INIT, init as *const c_void),
        b"il2cpp_init_utf16" => (&REAL_INIT_UTF16, init_utf16 as *const c_void),
        _ => return found,
    };
    slot.store(real as *mut c_void, Ordering::Release);
    GAME_ASSEMBLY.store(module, Ordering::Release);
    unsafe { core::mem::transmute::<*const c_void, FARPROC>(wrapper) }
}

unsafe extern "C" fn init(domain_name: *const c_char) -> i32 {
    let real = REAL_INIT.load(Ordering::Acquire);
    let real: Il2CppInit = unsafe { core::mem::transmute(real) };
    let result = unsafe { real(domain_name) };
    start_loader_once();
    result
}

unsafe extern "C" fn init_utf16(domain_name: *const u16) -> i32 {
    let real = REAL_INIT_UTF16.load(Ordering::Acquire);
    let real: Il2CppInitUtf16 = unsafe { core::mem::transmute(real) };
    let result = unsafe { real(domain_name) };
    start_loader_once();
    result
}

fn start_loader_once() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let outcome = std::panic::catch_unwind(start_loader)
            .unwrap_or_else(|_| Err("the bootstrap panicked".to_owned()));
        match outcome {
            Ok(()) => log("loader started"),
            Err(problem) => log(&format!("{problem}; the game runs without mods")),
        }
    });
}

fn start_loader() -> Result<(), String> {
    let instance = INSTANCE.get().ok_or("no instance was requested")?;
    let home = home().ok_or("the Patchbay folder could not be located")?;
    let file = launch::LaunchFile::path(&home, instance);
    let text = std::fs::read_to_string(&file)
        .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    let launch = launch::LaunchFile::parse(&text)?;

    let loader = wide(&launch.loader);
    let module = unsafe {
        LoadLibraryExW(
            loader.as_ptr(),
            core::ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if module.is_null() {
        let code = unsafe { GetLastError() };
        return Err(format!(
            "cannot load {} (Windows error {code})",
            launch.loader.display()
        ));
    }
    let start = unsafe { GetProcAddress(module, c"patchbay_loader_start".as_ptr().cast()) }
        .ok_or_else(|| format!("{} is not a Patchbay loader", launch.loader.display()))?;
    let start: LoaderStart = unsafe { core::mem::transmute(start) };

    let plan = wide(&launch.plan);
    let info = BootstrapInfo {
        size: size_of::<BootstrapInfo>() as u32,
        abi: ABI,
        game_assembly: GAME_ASSEMBLY.load(Ordering::Acquire),
        plan: plan.as_ptr(),
    };
    match unsafe { start(&info) } {
        0 => Ok(()),
        code => Err(format!(
            "the loader reported failure {code}; see its own log"
        )),
    }
}

fn home() -> Option<PathBuf> {
    static HOME: OnceLock<Option<PathBuf>> = OnceLock::new();
    HOME.get_or_init(|| {
        let game = std::env::current_exe().ok()?.parent()?.to_owned();
        let ini = std::fs::read_to_string(game.join(launch::HOME_FILE)).ok();
        launch::home_folder(ini.as_deref(), std::env::var_os("LOCALAPPDATA").as_deref())
    })
    .clone()
}

/// Appends to `<home>\logs\bootstrap.log`. Only reached on modded launches.
fn log(message: &str) {
    static FRESH: Once = Once::new();
    let Some(home) = home() else { return };
    let logs = home.join("logs");
    let _ = std::fs::create_dir_all(&logs);
    let path = logs.join("bootstrap.log");
    FRESH.call_once(|| {
        let _ = std::fs::remove_file(&path);
    });
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(file, "[bootstrap {}] {message}", env!("CARGO_PKG_VERSION"));
    }
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}
