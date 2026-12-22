//! Starts .NET inside the game process.
//!
//! This talks to `coreclr.dll` directly instead of going through `hostfxr`. That needs no runtime
//! installed on the player's computer, and the list of libraries that code may load is ours to
//! decide: an assembly that is not on the list does not exist as far as mods are concerned.

use core::ffi::{CStr, c_char, c_void};
use std::ffi::CString;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{GetLastError, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

type Initialize = unsafe extern "C" fn(
    exe_path: *const c_char,
    domain_name: *const c_char,
    property_count: i32,
    keys: *const *const c_char,
    values: *const *const c_char,
    host: *mut *mut c_void,
    domain: *mut u32,
) -> i32;

type CreateDelegate = unsafe extern "C" fn(
    host: *mut c_void,
    domain: u32,
    assembly: *const c_char,
    type_name: *const c_char,
    method: *const c_char,
    function: *mut *mut c_void,
) -> i32;

pub struct Runtime {
    host: *mut c_void,
    domain: u32,
    create_delegate: CreateDelegate,
}

impl Runtime {
    /// `folder` holds `coreclr.dll`; `trusted` lists every assembly that may be loaded by name.
    pub fn start(folder: &Path, trusted: &[PathBuf]) -> Result<Self, String> {
        let library = folder.join("coreclr.dll");
        let wide: Vec<u16> = library.as_os_str().encode_wide().chain(Some(0)).collect();
        let module = unsafe {
            LoadLibraryExW(
                wide.as_ptr(),
                core::ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if module.is_null() {
            let code = unsafe { GetLastError() };
            return Err(format!(
                "cannot load {} (Windows error {code})",
                library.display()
            ));
        }
        let initialize: Initialize =
            unsafe { core::mem::transmute(export(module, c"coreclr_initialize")?) };
        let create_delegate: CreateDelegate =
            unsafe { core::mem::transmute(export(module, c"coreclr_create_delegate")?) };

        let folder_text = text(folder)?;
        let list = trusted
            .iter()
            .map(|path| text(path))
            .collect::<Result<Vec<_>, _>>()?
            .join(";");
        let properties = [
            ("TRUSTED_PLATFORM_ASSEMBLIES", list),
            // Where .NET finds its own native helpers, such as the one for compression.
            ("NATIVE_DLL_SEARCH_DIRECTORIES", format!("{folder_text}\\")),
            ("APP_CONTEXT_BASE_DIRECTORY", format!("{folder_text}\\")),
            // Short pauses matter more than throughput in a rhythm game: collect in the background
            // and do not start a heap per processor core.
            ("System.GC.Concurrent", "true".to_owned()),
            ("System.GC.Server", "false".to_owned()),
        ];
        let keys = c_strings(properties.iter().map(|(key, _)| *key))?;
        let values = c_strings(properties.iter().map(|(_, value)| value.as_str()))?;
        let key_pointers: Vec<_> = keys.iter().map(|key| key.as_ptr()).collect();
        let value_pointers: Vec<_> = values.iter().map(|value| value.as_ptr()).collect();
        let game = std::env::current_exe().map_err(|error| error.to_string())?;
        let game = c_string(text(&game)?)?;

        let (mut host, mut domain) = (core::ptr::null_mut(), 0);
        let status = unsafe {
            initialize(
                game.as_ptr(),
                c"Patchbay".as_ptr(),
                key_pointers.len() as i32,
                key_pointers.as_ptr(),
                value_pointers.as_ptr(),
                &mut host,
                &mut domain,
            )
        };
        if status < 0 {
            return Err(format!(
                ".NET did not start (error 0x{:08X})",
                status as u32
            ));
        }
        Ok(Self {
            host,
            domain,
            create_delegate,
        })
    }

    /// Address of a static method marked `[UnmanagedCallersOnly]`.
    pub fn function(
        &self,
        assembly: &str,
        type_name: &str,
        method: &str,
    ) -> Result<*const c_void, String> {
        let names = c_strings([assembly, type_name, method])?;
        let mut function = core::ptr::null_mut();
        let status = unsafe {
            (self.create_delegate)(
                self.host,
                self.domain,
                names[0].as_ptr(),
                names[1].as_ptr(),
                names[2].as_ptr(),
                &mut function,
            )
        };
        if status < 0 || function.is_null() {
            return Err(format!(
                "cannot find {type_name}.{method} in {assembly} (error 0x{:08X})",
                status as u32
            ));
        }
        Ok(function)
    }
}

fn export(module: HMODULE, name: &CStr) -> Result<*const c_void, String> {
    unsafe { GetProcAddress(module, name.as_ptr().cast()) }
        .map(|function| function as *const c_void)
        .ok_or_else(|| format!("coreclr.dll has no function {}", name.to_string_lossy()))
}

fn text(path: &Path) -> Result<String, String> {
    path.to_str().map(str::to_owned).ok_or_else(|| {
        format!(
            "the path {} contains characters .NET cannot use",
            path.display()
        )
    })
}

fn c_string(text: impl Into<Vec<u8>>) -> Result<CString, String> {
    CString::new(text).map_err(|_| "a path contains a nul character".to_owned())
}

fn c_strings<'a>(texts: impl IntoIterator<Item = &'a str>) -> Result<Vec<CString>, String> {
    texts.into_iter().map(c_string).collect()
}
