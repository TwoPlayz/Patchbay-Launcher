//! Forwards every `version.dll` export to the copy in System32.
//!
//! The real library is loaded on the first call instead of in `DllMain`, because loading libraries
//! while the loader lock is held is not allowed.

use core::ffi::{CStr, c_void};
use core::sync::atomic::{AtomicPtr, Ordering};
use windows_sys::Win32::Foundation::{ERROR_PROC_NOT_FOUND, HMODULE, SetLastError};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

static SYSTEM_DLL: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());

/// Handle of `%SystemRoot%\System32\version.dll`. The full path matters: a bare `version.dll` would
/// give us our own module back.
fn system_dll() -> HMODULE {
    let cached = SYSTEM_DLL.load(Ordering::Acquire);
    if !cached.is_null() {
        return cached;
    }
    let mut path = [0u16; 320];
    let len = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), 260) } as usize;
    if len == 0 || len >= 260 {
        return core::ptr::null_mut();
    }
    for (slot, unit) in path[len..].iter_mut().zip("\\version.dll\0".encode_utf16()) {
        *slot = unit;
    }
    let module = unsafe {
        LoadLibraryExW(
            path.as_ptr(),
            core::ptr::null_mut(),
            LOAD_WITH_ALTERED_SEARCH_PATH,
        )
    };
    // Two threads may race here; both get the same handle and only a reference count differs.
    SYSTEM_DLL.store(module, Ordering::Release);
    module
}

fn resolve(name: &CStr) -> *mut c_void {
    let module = system_dll();
    if module.is_null() {
        return core::ptr::null_mut();
    }
    match unsafe { GetProcAddress(module, name.as_ptr().cast()) } {
        Some(function) => function as *mut c_void,
        None => core::ptr::null_mut(),
    }
}

macro_rules! forward {
    ($( $name:ident($($arg:ident: $ty:ty),*) -> $ret:ty; )*) => {$(
        #[unsafe(no_mangle)]
        unsafe extern "system" fn $name($($arg: $ty),*) -> $ret {
            static TARGET: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
            let mut target = TARGET.load(Ordering::Acquire);
            if target.is_null() {
                const NAME: &CStr = match CStr::from_bytes_with_nul(
                    concat!(stringify!($name), "\0").as_bytes()
                ) {
                    Ok(name) => name,
                    Err(_) => panic!("export name contains a nul"),
                };
                target = resolve(NAME);
                TARGET.store(target, Ordering::Release);
            }
            if target.is_null() {
                unsafe { SetLastError(ERROR_PROC_NOT_FOUND) };
                return 0 as $ret;
            }
            let target: unsafe extern "system" fn($($ty),*) -> $ret =
                unsafe { core::mem::transmute(target) };
            unsafe { target($($arg),*) }
        }
    )*};
}

type Ptr = *mut c_void;
type U32Ptr = *mut u32;

forward! {
    GetFileVersionInfoA(file: Ptr, handle: u32, len: u32, data: Ptr) -> i32;
    GetFileVersionInfoByHandle(flags: u32, file: Ptr, data: Ptr, len: U32Ptr) -> i32;
    GetFileVersionInfoExA(flags: u32, file: Ptr, handle: u32, len: u32, data: Ptr) -> i32;
    GetFileVersionInfoExW(flags: u32, file: Ptr, handle: u32, len: u32, data: Ptr) -> i32;
    GetFileVersionInfoSizeA(file: Ptr, handle: U32Ptr) -> u32;
    GetFileVersionInfoSizeExA(flags: u32, file: Ptr, handle: U32Ptr) -> u32;
    GetFileVersionInfoSizeExW(flags: u32, file: Ptr, handle: U32Ptr) -> u32;
    GetFileVersionInfoSizeW(file: Ptr, handle: U32Ptr) -> u32;
    GetFileVersionInfoW(file: Ptr, handle: u32, len: u32, data: Ptr) -> i32;
    VerFindFileA(flags: u32, file: Ptr, win_dir: Ptr, app_dir: Ptr, cur_dir: Ptr, cur_len: U32Ptr, dest_dir: Ptr, dest_len: U32Ptr) -> u32;
    VerFindFileW(flags: u32, file: Ptr, win_dir: Ptr, app_dir: Ptr, cur_dir: Ptr, cur_len: U32Ptr, dest_dir: Ptr, dest_len: U32Ptr) -> u32;
    VerInstallFileA(flags: u32, src_file: Ptr, dest_file: Ptr, src_dir: Ptr, dest_dir: Ptr, cur_dir: Ptr, tmp_file: Ptr, tmp_len: U32Ptr) -> u32;
    VerInstallFileW(flags: u32, src_file: Ptr, dest_file: Ptr, src_dir: Ptr, dest_dir: Ptr, cur_dir: Ptr, tmp_file: Ptr, tmp_len: U32Ptr) -> u32;
    VerLanguageNameA(lang: u32, name: Ptr, len: u32) -> u32;
    VerLanguageNameW(lang: u32, name: Ptr, len: u32) -> u32;
    VerQueryValueA(block: Ptr, sub_block: Ptr, buffer: Ptr, len: U32Ptr) -> i32;
    VerQueryValueW(block: Ptr, sub_block: Ptr, buffer: Ptr, len: U32Ptr) -> i32;
}
