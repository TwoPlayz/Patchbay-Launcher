//! Replaces one entry in a loaded module's import address table.

use core::ffi::{CStr, c_void};
use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::Diagnostics::Debug::{
    IMAGE_DIRECTORY_ENTRY_IMPORT, IMAGE_NT_HEADERS64,
};
use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::SystemServices::{
    IMAGE_DOS_HEADER, IMAGE_DOS_SIGNATURE, IMAGE_IMPORT_DESCRIPTOR, IMAGE_NT_SIGNATURE,
};

const ORDINAL_FLAG: u64 = 1 << 63;

/// Points the import `dll!function` of `module` at `replacement`.
///
/// Returns a short description of what went wrong, for the bootstrap log.
///
/// # Safety
/// `module` must be a module mapped by the Windows loader, and `replacement` must have the same
/// signature and calling convention as the function it replaces.
pub unsafe fn replace(
    module: HMODULE,
    dll: &str,
    function: &str,
    replacement: *const c_void,
) -> Result<(), &'static str> {
    let base = module as *const u8;
    let slot = unsafe { find_slot(base, dll, function) }?;
    let mut previous = 0;
    unsafe {
        if VirtualProtect(slot.cast(), size_of::<u64>(), PAGE_READWRITE, &mut previous) == 0 {
            return Err("the import table could not be made writable");
        }
        slot.write_volatile(replacement as u64);
        VirtualProtect(slot.cast(), size_of::<u64>(), previous, &mut previous);
    }
    Ok(())
}

unsafe fn find_slot(base: *const u8, dll: &str, function: &str) -> Result<*mut u64, &'static str> {
    unsafe {
        let dos = &*(base as *const IMAGE_DOS_HEADER);
        if dos.e_magic != IMAGE_DOS_SIGNATURE {
            return Err("not a PE image");
        }
        let nt = &*(base.offset(dos.e_lfanew as isize) as *const IMAGE_NT_HEADERS64);
        if nt.Signature != IMAGE_NT_SIGNATURE {
            return Err("not a PE image");
        }
        let directory =
            nt.OptionalHeader.DataDirectory[IMAGE_DIRECTORY_ENTRY_IMPORT as usize].VirtualAddress;
        if directory == 0 {
            return Err("the module imports nothing");
        }
        let mut descriptor = base.add(directory as usize) as *const IMAGE_IMPORT_DESCRIPTOR;
        while (*descriptor).Name != 0 {
            let name = CStr::from_ptr(base.add((*descriptor).Name as usize).cast());
            if name.to_bytes().eq_ignore_ascii_case(dll.as_bytes()) {
                // The name table is untouched by the loader; the address table holds the pointers.
                let mut names =
                    base.add((*descriptor).Anonymous.OriginalFirstThunk as usize) as *const u64;
                let mut slots = base.add((*descriptor).FirstThunk as usize) as *mut u64;
                while *names != 0 {
                    if *names & ORDINAL_FLAG == 0 {
                        // IMAGE_IMPORT_BY_NAME: a two byte hint, then the nul terminated name.
                        let import = CStr::from_ptr(base.add(*names as usize + 2).cast());
                        if import.to_bytes() == function.as_bytes() {
                            return Ok(slots);
                        }
                    }
                    names = names.add(1);
                    slots = slots.add(1);
                }
            }
            descriptor = descriptor.add(1);
        }
    }
    Err("the import was not found")
}
