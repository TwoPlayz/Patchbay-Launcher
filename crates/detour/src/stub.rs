//! The entry stub every hooked function jumps to.
//!
//! It stores the argument registers in a [`CallFrame`] on its own stack, calls the dispatcher, and
//! then either returns the dispatcher's result to the caller or raises an exception in the caller.

use core::ffi::c_void;
use iced_x86::code_asm::*;

/// Snapshot of one call, laid out for both the generated stub and the .NET side.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CallFrame {
    /// `rcx`, `rdx`, `r8`, `r9`: the first four argument slots when they hold integers or pointers.
    pub int: [u64; 4],
    /// Low halves of `xmm0`..`xmm3`: the same four slots when they hold floating point values.
    pub float: [u64; 4],
    /// The fifth and later argument slots, on the caller's stack.
    pub stack: *mut u64,
    /// Returned in `rax`. With [`OUTCOME_RAISE`] this is the exception to raise.
    pub result_int: u64,
    /// Returned in `xmm0`.
    pub result_float: u64,
}

/// Handles one call of a hooked function. Returns [`OUTCOME_RETURN`] or [`OUTCOME_RAISE`].
pub type Dispatcher = unsafe extern "C" fn(context: *mut c_void, frame: *mut CallFrame) -> u32;

/// Give `result_int` / `result_float` back to the caller.
pub const OUTCOME_RETURN: u32 = 0;
/// Raise the exception in `result_int` in the caller.
pub const OUTCOME_RAISE: u32 = 1;

const FRAME: usize = 0x20; // above the shadow space for the dispatcher call
/// Keeps `rsp` 16-byte aligned: 8 (return address) + 0x88 = 0x90.
const STACK: usize = 0x88;

/// `UNWIND_INFO` for `sub rsp, 0x88` as the whole prologue.
pub const UNWIND_INFO: [u8; 8] = [
    1, // version 1, no handler
    7, // prologue length: the `sub` instruction
    2, // two unwind code slots
    0, // no frame register
    7,
    0x01, // at offset 7: UWOP_ALLOC_LARGE, size / 8 in the next slot
    (STACK / 8) as u8,
    0,
];

pub fn assemble(
    address: *const u8,
    context: *mut c_void,
    dispatcher: Dispatcher,
    raise: *const c_void,
) -> Vec<u8> {
    build(address, context, dispatcher, raise)
        .expect("the stub is made of fixed, valid instructions")
}

fn build(
    address: *const u8,
    context: *mut c_void,
    dispatcher: Dispatcher,
    raise: *const c_void,
) -> Result<Vec<u8>, IcedError> {
    let field = |offset: usize| rsp + (FRAME + offset) as i32;
    let mut a = CodeAssembler::new(64)?;
    let mut raise_label = a.create_label();

    a.sub(rsp, STACK as i32)?;
    a.mov(qword_ptr(field(core::mem::offset_of!(CallFrame, int))), rcx)?;
    a.mov(
        qword_ptr(field(core::mem::offset_of!(CallFrame, int) + 8)),
        rdx,
    )?;
    a.mov(
        qword_ptr(field(core::mem::offset_of!(CallFrame, int) + 16)),
        r8,
    )?;
    a.mov(
        qword_ptr(field(core::mem::offset_of!(CallFrame, int) + 24)),
        r9,
    )?;
    a.movsd_2(
        qword_ptr(field(core::mem::offset_of!(CallFrame, float))),
        xmm0,
    )?;
    a.movsd_2(
        qword_ptr(field(core::mem::offset_of!(CallFrame, float) + 8)),
        xmm1,
    )?;
    a.movsd_2(
        qword_ptr(field(core::mem::offset_of!(CallFrame, float) + 16)),
        xmm2,
    )?;
    a.movsd_2(
        qword_ptr(field(core::mem::offset_of!(CallFrame, float) + 24)),
        xmm3,
    )?;
    // The caller's fifth argument: our stack, the return address, the caller's shadow space.
    a.lea(rax, qword_ptr(rsp + (STACK + 8 + 0x20) as i32))?;
    a.mov(
        qword_ptr(field(core::mem::offset_of!(CallFrame, stack))),
        rax,
    )?;
    a.xor(eax, eax)?;
    a.mov(
        qword_ptr(field(core::mem::offset_of!(CallFrame, result_int))),
        rax,
    )?;
    a.mov(
        qword_ptr(field(core::mem::offset_of!(CallFrame, result_float))),
        rax,
    )?;

    a.mov(rcx, context as u64)?;
    a.lea(rdx, qword_ptr(field(0)))?;
    a.mov(rax, dispatcher as usize as u64)?;
    a.call(rax)?;

    a.test(eax, eax)?;
    a.jne(raise_label)?;
    a.mov(
        rax,
        qword_ptr(field(core::mem::offset_of!(CallFrame, result_int))),
    )?;
    a.movsd_2(
        xmm0,
        qword_ptr(field(core::mem::offset_of!(CallFrame, result_float))),
    )?;
    a.add(rsp, STACK as i32)?;
    a.ret()?;

    // Leave this frame first, then jump: the exception starts in the caller, as if the original
    // function had thrown it.
    a.set_label(&mut raise_label)?;
    a.mov(
        rcx,
        qword_ptr(field(core::mem::offset_of!(CallFrame, result_int))),
    )?;
    a.mov(rax, raise as u64)?;
    a.add(rsp, STACK as i32)?;
    a.jmp(rax)?;
    a.assemble(address as u64)
}
