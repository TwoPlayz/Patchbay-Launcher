//! Calls a native function with any argument list and catches IL2CPP exceptions.
//!
//! IL2CPP throws C# exceptions as C++ exceptions of type `Il2CppExceptionWrapper`, a struct whose
//! only field points at the exception object. Rust cannot catch C++ exceptions, so the call sits in
//! a small assembly routine with a structured exception handler. Only that one exception type is
//! caught; crashes such as access violations keep their normal behaviour.

use core::ffi::{CStr, c_char, c_void};
use windows_sys::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS;

/// Largest number of 8-byte argument slots [`call`] accepts.
pub const MAX_ARGS: usize = 64;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CallResult {
    /// `rax`
    pub int: u64,
    /// Low half of `xmm0`
    pub float: u64,
    /// The exception object if the function threw, otherwise null.
    pub exception: *mut c_void,
}

impl CallResult {
    pub const EMPTY: Self = Self {
        int: 0,
        float: 0,
        exception: core::ptr::null_mut(),
    };
}

/// Calls `target` and stores what it returned, or the exception it threw, in `result`.
///
/// Every argument takes one slot. The first four are placed in both the integer and the floating
/// point registers, so the caller does not have to say which is which. A struct larger than eight
/// bytes is passed as the address of a copy, as the Windows x64 convention demands.
///
/// `result` should live on the stack of the calling thread: the IL2CPP garbage collector scans
/// stacks, which keeps a caught exception object alive until the caller has dealt with it.
///
/// # Safety
/// `target` must be callable with these arguments. `args` must point at `count` slots, or at four
/// if `count` is smaller.
pub unsafe extern "C" fn call(
    target: *const c_void,
    args: *const u64,
    count: usize,
    result: *mut CallResult,
) {
    // A panic cannot cross this boundary: it aborts, which is right for a corrupted argument list.
    assert!(
        count <= MAX_ARGS,
        "a function with {count} arguments is not supported"
    );
    unsafe {
        *result = CallResult::EMPTY;
        patchbay_guarded_call(target, args, count, result);
    }
}

unsafe extern "C" {
    fn patchbay_guarded_call(
        target: *const c_void,
        args: *const u64,
        count: usize,
        result: *mut CallResult,
    );
}

core::arch::global_asm!(
    r#"
    .text
    .p2align 4
    .globl patchbay_guarded_call
    .def patchbay_guarded_call; .scl 2; .type 32; .endef
    .seh_proc patchbay_guarded_call
patchbay_guarded_call:
    push rbp
    .seh_pushreg rbp
    push rbx
    .seh_pushreg rbx
    push rsi
    .seh_pushreg rsi
    push rdi
    .seh_pushreg rdi
    sub rsp, 8
    .seh_stackalloc 8
    mov rbp, rsp
    .seh_setframe rbp, 0
    .seh_endprologue

    mov [rbp], r9               # for the exception filter, which gets this frame's address
    mov rbx, r9
    mov rsi, rdx
    mov rax, rcx

    mov rdi, r8                 # room for max(count, 4) slots, rounded up to 16 bytes
    cmp rdi, 4
    jae 2f
    mov rdi, 4
2:  lea rcx, [rdi*8 + 15]
    and rcx, -16
    sub rsp, rcx

    mov rcx, 4                  # slots five and up go on the stack
3:  cmp rcx, r8
    jae 4f
    mov r10, [rsi + rcx*8]
    mov [rsp + rcx*8], r10
    inc rcx
    jmp 3b

4:  mov rcx, [rsi]
    mov rdx, [rsi + 8]
    mov r8, [rsi + 16]
    mov r9, [rsi + 24]
    movq xmm0, rcx
    movq xmm1, rdx
    movq xmm2, r8
    movq xmm3, r9
.Lpatchbay_try_begin:
    call rax
    nop
.Lpatchbay_try_end:
    mov [rbx], rax
    movsd qword ptr [rbx + 8], xmm0
.Lpatchbay_leave:
    lea rsp, [rbp + 8]
    pop rdi
    pop rsi
    pop rbx
    pop rbp
    ret
.Lpatchbay_caught:
    jmp .Lpatchbay_leave

    .seh_handler __C_specific_handler, @except
    .seh_handlerdata
    .long 1
    .long .Lpatchbay_try_begin@IMGREL
    .long .Lpatchbay_try_end@IMGREL
    .long {filter}@IMGREL
    .long .Lpatchbay_caught@IMGREL
    .text
    .seh_endproc
"#,
    filter = sym exception_filter,
);

const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
const EXCEPTION_EXECUTE_HANDLER: i32 = 1;
/// "msc" | 0xE0000000: a C++ exception thrown by Microsoft's runtime.
const CPP_EXCEPTION: u32 = 0xE06D_7363;

/// Runs before anything is unwound, while the thrown object is still intact.
unsafe extern "C" fn exception_filter(
    pointers: *const EXCEPTION_POINTERS,
    frame: *const *mut CallResult,
) -> i32 {
    unsafe {
        let record = &*(*pointers).ExceptionRecord;
        if record.ExceptionCode as u32 != CPP_EXCEPTION || record.NumberParameters < 4 {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        let [_, object, throw_info, image_base, ..] = record.ExceptionInformation;
        if object == 0 || !throws_il2cpp_exception(throw_info, image_base) {
            return EXCEPTION_CONTINUE_SEARCH;
        }
        (**frame).exception = *(object as *const *mut c_void);
        EXCEPTION_EXECUTE_HANDLER
    }
}

/// Reads the C++ type name from the compiler's throw information:
/// `ThrowInfo.pCatchableTypeArray` → first `CatchableType.pType` → `TypeDescriptor.name`.
/// All links are offsets from the image that threw.
unsafe fn throws_il2cpp_exception(throw_info: usize, image_base: usize) -> bool {
    if throw_info == 0 || image_base == 0 {
        return false;
    }
    unsafe {
        let offset = |address: usize| *(address as *const u32) as usize;
        let types = offset(throw_info + 12);
        if types == 0 || offset(image_base + types) == 0 {
            return false;
        }
        let first = offset(image_base + types + 4);
        let descriptor = offset(image_base + first + 4);
        // TypeDescriptor: vtable pointer, spare pointer, then the decorated name.
        let name = CStr::from_ptr((image_base + descriptor + 16) as *const c_char);
        name.to_bytes() == b".?AUIl2CppExceptionWrapper@@"
    }
}
