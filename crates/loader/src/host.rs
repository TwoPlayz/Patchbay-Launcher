//! What the native half offers to `Patchbay.Runtime`, and the call that starts it.

use crate::{clr, log};
use core::ffi::{c_char, c_void};
use patchbay_detour::{CallResult, Dispatcher, Engine, Hook};
use patchbay_plan::Plan;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::{Mutex, MutexGuard};
use windows_sys::Win32::System::LibraryLoader::GetProcAddress;

/// Version of [`HostApi`]. `Patchbay.Runtime` refuses any other number.
const HOST_ABI: u32 = 1;

/// Function table for the managed side. The C# mirror is `Patchbay.Runtime.HostApi`.
#[repr(C)]
struct HostApi {
    size: u32,
    abi: u32,
    /// Where `GameAssembly.dll` is mapped.
    game_assembly: *mut c_void,
    log: unsafe extern "C" fn(level: u32, source: Text, text: Text),
    /// Address of an exported IL2CPP function, or null.
    il2cpp_export: unsafe extern "C" fn(name: *const c_char) -> *const c_void,
    /// Calls a native function and hands back an IL2CPP exception instead of letting it escape.
    call: unsafe extern "C" fn(*const c_void, *const u64, usize, *mut CallResult),
    install_hook:
        unsafe extern "C" fn(*const c_void, *mut c_void, Dispatcher, *mut HookInfo) -> u32,
    remove_hook: unsafe extern "C" fn(id: u32) -> u32,
}

/// UTF-16 text owned by the caller.
#[repr(C)]
#[derive(Clone, Copy)]
struct Text {
    start: *const u16,
    len: usize,
}

impl Text {
    unsafe fn read(self) -> String {
        if self.len == 0 {
            return String::new();
        }
        String::from_utf16_lossy(unsafe { core::slice::from_raw_parts(self.start, self.len) })
    }
}

/// Filled in by `install_hook`: the hook if it returns zero, otherwise why it was refused.
#[repr(C)]
struct HookInfo {
    id: u32,
    problem_len: u32,
    original: *const c_void,
    /// UTF-8
    problem: [u8; 256],
}

type Start = unsafe extern "C" fn(*const HostApi, plan: Text) -> u32;

struct Hooks {
    engine: Engine,
    /// The index is the id handed out. Entries are never dropped: a thread may still be running in
    /// the trampoline of a removed hook.
    installed: Vec<Hook>,
}

static HOOKS: Mutex<Option<Hooks>> = Mutex::new(None);
static GAME_ASSEMBLY: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());

pub fn start(
    runtime: &clr::Runtime,
    plan: &Plan,
    game_assembly: *mut c_void,
) -> Result<(), String> {
    GAME_ASSEMBLY.store(game_assembly, Ordering::Release);
    let raise = unsafe { il2cpp_export(c"il2cpp_raise_exception".as_ptr()) };
    if raise.is_null() {
        return Err("the game does not export il2cpp_raise_exception".to_owned());
    }
    *hooks() = Some(Hooks {
        engine: Engine::new(raise),
        installed: Vec::new(),
    });

    let start = runtime.function("Patchbay.Runtime", "Patchbay.Runtime.Entry", "Start")?;
    let start: Start = unsafe { core::mem::transmute(start) };
    let host: &'static HostApi = Box::leak(Box::new(HostApi {
        size: size_of::<HostApi>() as u32,
        abi: HOST_ABI,
        game_assembly,
        log: log_message,
        il2cpp_export,
        call: patchbay_detour::call,
        install_hook,
        remove_hook,
    }));
    let json: Vec<u16> = plan.to_json().encode_utf16().collect();
    match unsafe {
        start(
            host,
            Text {
                start: json.as_ptr(),
                len: json.len(),
            },
        )
    } {
        0 => Ok(()),
        code => Err(format!("the mod runtime failed to start (code {code})")),
    }
}

unsafe extern "C" fn log_message(level: u32, source: Text, text: Text) {
    let (source, text) = unsafe { (source.read(), text.read()) };
    log::write(log::Level::from_number(level), &source, &text);
}

unsafe extern "C" fn il2cpp_export(name: *const c_char) -> *const c_void {
    match unsafe { GetProcAddress(GAME_ASSEMBLY.load(Ordering::Acquire), name.cast()) } {
        Some(function) => function as *const c_void,
        None => core::ptr::null(),
    }
}

unsafe extern "C" fn install_hook(
    target: *const c_void,
    context: *mut c_void,
    dispatcher: Dispatcher,
    info: *mut HookInfo,
) -> u32 {
    let info = unsafe { &mut *info };
    let outcome = std::panic::catch_unwind(|| {
        let mut hooks = hooks();
        let hooks = hooks.as_mut().ok_or("the loader is not running")?;
        let hook = unsafe { hooks.engine.install(target, context, dispatcher) }
            .map_err(|error| error.to_string())?;
        let original = hook.original() as usize;
        hooks.installed.push(hook);
        Ok::<_, String>((hooks.installed.len() as u32 - 1, original))
    });
    match outcome.unwrap_or_else(|_| Err("internal error while installing the hook".to_owned())) {
        Ok((id, original)) => {
            (info.id, info.original) = (id, original as *const c_void);
            0
        }
        Err(problem) => {
            let mut len = problem.len().min(info.problem.len());
            while !problem.is_char_boundary(len) {
                len -= 1;
            }
            info.problem[..len].copy_from_slice(&problem.as_bytes()[..len]);
            info.problem_len = len as u32;
            1
        }
    }
}

unsafe extern "C" fn remove_hook(id: u32) -> u32 {
    let mut hooks = hooks();
    let Some(hooks) = hooks.as_mut() else {
        return 1;
    };
    let Some(hook) = hooks.installed.get(id as usize) else {
        return 1;
    };
    match unsafe { hooks.engine.remove(hook) } {
        Ok(()) => 0,
        Err(error) => {
            log::error(&format!("cannot remove a hook: {error}"));
            1
        }
    }
}

fn hooks() -> MutexGuard<'static, Option<Hooks>> {
    HOOKS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}
