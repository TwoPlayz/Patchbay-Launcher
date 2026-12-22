//! Inline hooks and exception-safe calls for native x64 functions on Windows.
//!
//! IL2CPP turns every C# method into an ordinary native function, so changing what a method does
//! means redirecting that function. [`Engine::install`] overwrites the first five bytes of a
//! function with a jump to a generated entry stub. The stub stores the argument registers in a
//! [`CallFrame`] and calls one dispatcher, whatever the function's signature is. The overwritten
//! instructions are moved to a *trampoline*, through which the original stays callable.
//!
//! [`call`] is the other direction: it calls any native function with up to 64 argument slots and
//! turns an IL2CPP exception into a return value. Letting such an exception travel into .NET
//! frames would kill the process.
//!
//! What this crate refuses to do, instead of corrupting the game:
//! * hook a function that is too short to hold the jump,
//! * hook a function that jumps back into the bytes that would be overwritten.
#![cfg(all(windows, target_arch = "x86_64"))]

mod call;
mod freeze;
mod memory;
mod relocate;
mod stub;

pub use call::{CallResult, MAX_ARGS, call};
pub use stub::{CallFrame, Dispatcher, OUTCOME_RAISE, OUTCOME_RETURN};

use core::ffi::c_void;
use memory::Regions;
use std::fmt;

/// Length of `jmp rel32`.
const JUMP_LEN: usize = 5;

/// Creates hooks and owns the executable memory they need.
///
/// Memory is never given back: a thread may still be running inside a stub or trampoline after the
/// hook was removed.
pub struct Engine {
    regions: Regions,
    raise: *const c_void,
}

// The raw pointers are addresses of code, valid for the whole process lifetime.
unsafe impl Send for Engine {}

/// One hooked function.
#[derive(Debug)]
pub struct Hook {
    target: *mut u8,
    original: *const c_void,
    saved: [u8; JUMP_LEN],
}

unsafe impl Send for Hook {}
unsafe impl Sync for Hook {}

impl Hook {
    /// Address that runs the unmodified function.
    pub fn original(&self) -> *const c_void {
        self.original
    }

    /// Address of the hooked function.
    pub fn target(&self) -> *const c_void {
        self.target as *const c_void
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookError {
    /// The function ends before there is room for the jump.
    TooShort { bytes: usize },
    /// A loop or branch in the function lands inside the bytes that would be overwritten.
    JumpIntoStart { offset: usize },
    /// The first instructions could not be decoded or moved.
    CannotMove,
    /// The function already starts with a jump placed by someone else.
    AlreadyHooked,
    /// No free memory within two gigabytes of the function.
    NoMemoryNearby,
    /// Windows refused to change the page protection.
    Protected { code: u32 },
}

impl fmt::Display for HookError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooShort { bytes } => {
                write!(
                    f,
                    "the function is only {bytes} bytes long, too short to hook"
                )
            }
            Self::JumpIntoStart { offset } => write!(
                f,
                "the function jumps back to its own start (offset {offset}), which a hook would overwrite"
            ),
            Self::CannotMove => write!(f, "the first instructions of the function cannot be moved"),
            Self::AlreadyHooked => write!(f, "the function is already hooked by another program"),
            Self::NoMemoryNearby => write!(f, "no free memory near the function"),
            Self::Protected { code } => {
                write!(
                    f,
                    "Windows refused to make the function writable (error {code})"
                )
            }
        }
    }
}

impl std::error::Error for HookError {}

impl Engine {
    /// `raise` is called with the exception pointer when a dispatcher returns [`OUTCOME_RAISE`].
    /// It must not return (`il2cpp_raise_exception`).
    pub fn new(raise: *const c_void) -> Self {
        Self {
            regions: Regions::default(),
            raise,
        }
    }

    /// Redirects `target` to `dispatcher`.
    ///
    /// # Safety
    /// `target` must be the first byte of a function. `context` must stay valid for the rest of the
    /// process, and `dispatcher` must be callable from every thread that calls `target`.
    pub unsafe fn install(
        &mut self,
        target: *const c_void,
        context: *mut c_void,
        dispatcher: Dispatcher,
    ) -> Result<Hook, HookError> {
        let target = target as *mut u8;
        if unsafe { *target } == 0xE9 {
            return Err(HookError::AlreadyHooked);
        }
        let start = unsafe { relocate::Start::read(target) }?;
        let slot = self
            .regions
            .slot_near(target)
            .ok_or(HookError::NoMemoryNearby)?;

        let stub = stub::assemble(slot.stub_address(), context, dispatcher, self.raise);
        let moved = start.move_to(slot.trampoline_address())?;
        slot.write(&stub, &moved.code)
            .ok_or(HookError::NoMemoryNearby)?;

        let mut jump = [0xE9, 0, 0, 0, 0];
        let distance = slot.stub_address() as i64 - (target as i64 + JUMP_LEN as i64);
        let distance = i32::try_from(distance).map_err(|_| HookError::NoMemoryNearby)?;
        jump[1..].copy_from_slice(&distance.to_le_bytes());

        let mut saved = [0u8; JUMP_LEN];
        unsafe { core::ptr::copy_nonoverlapping(target, saved.as_mut_ptr(), JUMP_LEN) };
        let forward = |rip: usize| {
            moved.offsets.iter().find_map(|&(old, new)| {
                (rip == target as usize + old && old != 0)
                    .then(|| slot.trampoline_address() as usize + new)
            })
        };
        unsafe { freeze::write_code(target, &jump, &forward) }
            .map_err(|code| HookError::Protected { code })?;
        Ok(Hook {
            target,
            original: slot.trampoline_address() as *const c_void,
            saved,
        })
    }

    /// Restores the original function. The trampoline stays valid.
    ///
    /// # Safety
    /// The module that contains the function must still be loaded.
    pub unsafe fn remove(&mut self, hook: &Hook) -> Result<(), HookError> {
        unsafe { freeze::write_code(hook.target, &hook.saved, &|_| None) }
            .map_err(|code| HookError::Protected { code })
    }
}

#[cfg(test)]
mod tests;
