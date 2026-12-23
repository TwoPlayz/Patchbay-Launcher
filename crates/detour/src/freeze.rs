//! Rewrites code while every other thread of the process is suspended.
//!
//! A thread could be halfway through the instructions being replaced. Suspending all threads and
//! moving such a thread to the matching place in the trampoline closes that window.

use core::ffi::c_void;
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HANDLE};
use windows_sys::Win32::System::Diagnostics::Debug::{
    CONTEXT, CONTEXT_CONTROL_AMD64, FlushInstructionCache, GetThreadContext, SetThreadContext,
};
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThreadId, GetThreadId, ResumeThread, SuspendThread,
    THREAD_GET_CONTEXT, THREAD_QUERY_LIMITED_INFORMATION, THREAD_SET_CONTEXT,
    THREAD_SUSPEND_RESUME,
};

/// Writes `code` over `target`. `forward` maps an instruction pointer inside the old code to the
/// place where that thread should continue.
///
/// # Safety
/// `target` must be mapped code at least as long as `code`.
pub unsafe fn write_code(
    target: *mut u8,
    code: &[u8],
    forward: &dyn Fn(usize) -> Option<usize>,
) -> Result<(), u32> {
    let mut previous = 0;
    unsafe {
        if VirtualProtect(
            target.cast(),
            code.len(),
            PAGE_EXECUTE_READWRITE,
            &mut previous,
        ) == 0
        {
            return Err(GetLastError());
        }
        {
            let _others = Suspended::all_other_threads(
                target as usize..target as usize + code.len(),
                forward,
            );
            core::ptr::copy_nonoverlapping(code.as_ptr(), target, code.len());
            FlushInstructionCache(GetCurrentProcess(), target as *const c_void, code.len());
        }
        VirtualProtect(target.cast(), code.len(), previous, &mut previous);
    }
    Ok(())
}

/// `GetThreadContext` needs 16-byte alignment, which the plain structure does not promise.
#[repr(C, align(16))]
struct AlignedContext(CONTEXT);

struct Suspended(Vec<HANDLE>);

impl Suspended {
    fn all_other_threads(
        range: core::ops::Range<usize>,
        forward: &dyn Fn(usize) -> Option<usize>,
    ) -> Self {
        // Collect first: once threads are suspended nothing may allocate or free, because one of them
        // could be holding the heap lock. So the context is not in a box either.
        let mut threads = open_other_threads();
        let mut context: AlignedContext = unsafe { core::mem::zeroed() };
        threads.retain(|&thread| {
            let suspended = unsafe { SuspendThread(thread) } != u32::MAX;
            if !suspended {
                unsafe { CloseHandle(thread) };
            }
            suspended
        });
        for &thread in &threads {
            context.0.ContextFlags = CONTEXT_CONTROL_AMD64;
            // Reading the context also waits until the thread has really stopped.
            if unsafe { GetThreadContext(thread, &mut context.0) } == 0 {
                continue;
            }
            let rip = context.0.Rip as usize;
            if range.contains(&rip)
                && let Some(new) = forward(rip)
            {
                context.0.Rip = new as u64;
                unsafe { SetThreadContext(thread, &context.0) };
            }
        }
        Self(threads)
    }
}

impl Drop for Suspended {
    fn drop(&mut self) {
        for &thread in &self.0 {
            unsafe {
                ResumeThread(thread);
                CloseHandle(thread);
            }
        }
    }
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    /// Walks the threads of one process. The documented alternative takes a snapshot of every
    /// thread on the computer, which costs about a tenth of a second per hook.
    fn NtGetNextThread(
        process: HANDLE,
        previous: HANDLE,
        access: u32,
        attributes: u32,
        flags: u32,
        next: *mut HANDLE,
    ) -> i32;
}

fn open_other_threads() -> Vec<HANDLE> {
    let access = THREAD_SUSPEND_RESUME
        | THREAD_GET_CONTEXT
        | THREAD_SET_CONTEXT
        | THREAD_QUERY_LIMITED_INFORMATION;
    let mut handles = Vec::with_capacity(256);
    let mut own: HANDLE = core::ptr::null_mut();
    let mut previous: HANDLE = core::ptr::null_mut();
    unsafe {
        let (process, current) = (GetCurrentProcess(), GetCurrentThreadId());
        loop {
            let mut next = core::ptr::null_mut();
            if NtGetNextThread(process, previous, access, 0, 0, &mut next) < 0 {
                break;
            }
            // `previous` has to stay open until the next step, so our own thread is closed last.
            if GetThreadId(next) == current {
                own = next;
            } else {
                handles.push(next);
            }
            previous = next;
        }
        if !own.is_null() {
            CloseHandle(own);
        }
    }
    handles
}
