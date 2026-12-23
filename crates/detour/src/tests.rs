use super::*;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};

// Functions with exact machine code, so each test covers one shape of function start.
core::arch::global_asm!(
    r#"
    .text
    .p2align 4
    .globl pb_test_add                 # plain start
pb_test_add:
    lea rax, [rcx + rdx]
    add rax, 0
    ret
    .p2align 4, 0xCC

    .globl pb_test_rip                 # first instruction reads through rip
pb_test_rip:
    mov rax, qword ptr [rip + pb_test_value]
    add rax, rcx
    ret
    .p2align 4, 0xCC

    .globl pb_test_branch              # short conditional jump out of the start
pb_test_branch:
    test rcx, rcx
    je 1f
    mov eax, 1
    ret
1:  mov eax, 2
    ret
    .p2align 4, 0xCC

    .globl pb_test_loop                # jumps back into its first five bytes
pb_test_loop:
    xor eax, eax
1:  inc rax
    dec rcx
    jnz 1b
    ret
    .p2align 4, 0xCC

    .globl pb_test_tiny                # three bytes, followed by padding
pb_test_tiny:
    xor eax, eax
    ret
    .p2align 4, 0xCC

    .globl pb_test_crowded             # three bytes, directly followed by other code
pb_test_crowded:
    xor eax, eax
    ret
    .globl pb_test_crowded_next
pb_test_crowded_next:
    mov eax, 7
    ret
    .p2align 4, 0xCC

    .globl pb_test_mixed               # (int, double, int, double, int, double) -> double
pb_test_mixed:
    cvtsi2sd xmm0, rcx
    addsd xmm0, xmm1
    cvtsi2sd xmm2, r8
    addsd xmm0, xmm2
    addsd xmm0, xmm3
    cvtsi2sd xmm2, qword ptr [rsp + 40]
    addsd xmm0, xmm2
    addsd xmm0, qword ptr [rsp + 48]
    ret
    .p2align 4, 0xCC

    .data
    .p2align 3
pb_test_value:
    .quad 40
    .text
"#
);

unsafe extern "C" {
    fn pb_test_add(a: u64, b: u64) -> u64;
    fn pb_test_rip(a: u64) -> u64;
    fn pb_test_branch(a: u64) -> u64;
    fn pb_test_loop(a: u64) -> u64;
    fn pb_test_tiny() -> u64;
    fn pb_test_crowded() -> u64;
    fn pb_test_crowded_next() -> u64;
    fn pb_test_mixed(a: i64, b: f64, c: i64, d: f64, e: i64, f: f64) -> f64;
}

/// Hooks are process-wide and freezing suspends every thread, so tests that hook take turns.
static TURN: Mutex<()> = Mutex::new(());

fn turn() -> std::sync::MutexGuard<'static, ()> {
    TURN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What a test hook does: calls the original with the same registers and adds `bonus`.
struct Probe {
    original: AtomicPtr<c_void>,
    calls: AtomicUsize,
    bonus: u64,
}

impl Probe {
    fn leak(bonus: u64) -> &'static Self {
        Box::leak(Box::new(Self {
            original: AtomicPtr::default(),
            calls: AtomicUsize::new(0),
            bonus,
        }))
    }
}

unsafe extern "C" fn probe(context: *mut c_void, frame: *mut CallFrame) -> u32 {
    let (probe, frame) = unsafe { (&*(context as *const Probe), &mut *frame) };
    probe.calls.fetch_add(1, Ordering::Relaxed);
    let mut original = probe.original.load(Ordering::Acquire);
    while original.is_null() {
        std::hint::spin_loop();
        original = probe.original.load(Ordering::Acquire);
    }
    let mut result = CallResult::EMPTY;
    unsafe { call(original, frame.int.as_ptr(), 4, &mut result) };
    frame.result_int = result.int + probe.bonus;
    frame.result_float = result.float;
    OUTCOME_RETURN
}

fn hook(
    engine: &mut Engine,
    target: *const c_void,
    probe_data: &'static Probe,
) -> Result<Hook, HookError> {
    let context = probe_data as *const Probe as *mut c_void;
    let hook = unsafe { engine.install(target, context, probe) }?;
    probe_data
        .original
        .store(hook.original() as *mut c_void, Ordering::Release);
    Ok(hook)
}

fn engine() -> Engine {
    Engine::new(core::ptr::null())
}

#[test]
fn redirects_calls_and_keeps_the_original() {
    let _turn = turn();
    let mut engine = engine();
    let data = Probe::leak(1000);
    let hook = hook(&mut engine, pb_test_add as *const c_void, data).unwrap();
    assert_eq!(unsafe { pb_test_add(2, 3) }, 1005);
    assert_eq!(data.calls.load(Ordering::Relaxed), 1);
    let original: unsafe extern "C" fn(u64, u64) -> u64 =
        unsafe { core::mem::transmute(hook.original()) };
    assert_eq!(unsafe { original(2, 3) }, 5);
    unsafe { engine.remove(&hook) }.unwrap();
    assert_eq!(unsafe { pb_test_add(2, 3) }, 5);
    assert_eq!(data.calls.load(Ordering::Relaxed), 1);
}

#[test]
fn moves_rip_relative_and_branching_starts() {
    let _turn = turn();
    let mut engine = engine();
    let rip = hook(&mut engine, pb_test_rip as *const c_void, Probe::leak(100)).unwrap();
    let branch = hook(
        &mut engine,
        pb_test_branch as *const c_void,
        Probe::leak(100),
    )
    .unwrap();
    assert_eq!(unsafe { pb_test_rip(2) }, 142);
    assert_eq!(unsafe { pb_test_branch(9) }, 101);
    assert_eq!(unsafe { pb_test_branch(0) }, 102);
    unsafe {
        engine.remove(&rip).unwrap();
        engine.remove(&branch).unwrap();
        assert_eq!(pb_test_rip(2), 42);
        assert_eq!((pb_test_branch(9), pb_test_branch(0)), (1, 2));
    }
}

#[test]
fn uses_padding_but_never_the_next_function() {
    let _turn = turn();
    let mut engine = engine();
    let tiny = hook(&mut engine, pb_test_tiny as *const c_void, Probe::leak(5)).unwrap();
    assert_eq!(unsafe { pb_test_tiny() }, 5);
    unsafe { engine.remove(&tiny) }.unwrap();
    assert_eq!(unsafe { pb_test_tiny() }, 0);

    let error = hook(
        &mut engine,
        pb_test_crowded as *const c_void,
        Probe::leak(5),
    )
    .unwrap_err();
    assert_eq!(error, HookError::TooShort { bytes: 3 });
    assert_eq!(
        unsafe { (pb_test_crowded(), pb_test_crowded_next()) },
        (0, 7)
    );
}

#[test]
fn refuses_a_loop_into_the_start() {
    let _turn = turn();
    let mut engine = engine();
    let error = hook(&mut engine, pb_test_loop as *const c_void, Probe::leak(0)).unwrap_err();
    assert_eq!(error, HookError::JumpIntoStart { offset: 2 });
    assert_eq!(unsafe { pb_test_loop(6) }, 6);
}

#[test]
fn refuses_a_function_someone_else_hooked() {
    let _turn = turn();
    let mut engine = engine();
    let first = hook(&mut engine, pb_test_add as *const c_void, Probe::leak(1)).unwrap();
    let error = hook(&mut engine, pb_test_add as *const c_void, Probe::leak(1)).unwrap_err();
    assert_eq!(error, HookError::AlreadyHooked);
    unsafe { engine.remove(&first) }.unwrap();
}

/// Reads all six arguments out of the frame and returns their sum as a double.
unsafe extern "C" fn sum_arguments(_context: *mut c_void, frame: *mut CallFrame) -> u32 {
    let frame = unsafe { &mut *frame };
    let stack = |index| unsafe { *frame.stack.add(index) };
    let sum = frame.int[0] as i64 as f64
        + f64::from_bits(frame.float[1])
        + frame.int[2] as i64 as f64
        + f64::from_bits(frame.float[3])
        + stack(0) as i64 as f64
        + f64::from_bits(stack(1));
    frame.result_float = (sum * 10.0).to_bits();
    OUTCOME_RETURN
}

#[test]
fn frame_holds_every_kind_of_argument() {
    let _turn = turn();
    let mut engine = engine();
    let expected = unsafe { pb_test_mixed(1, 2.5, 3, 4.25, -5, 6.125) };
    assert_eq!(expected, 11.875);
    let hook = unsafe {
        engine.install(
            pb_test_mixed as *const c_void,
            core::ptr::null_mut(),
            sum_arguments,
        )
    }
    .unwrap();
    assert_eq!(unsafe { pb_test_mixed(1, 2.5, 3, 4.25, -5, 6.125) }, 118.75);
    unsafe { engine.remove(&hook) }.unwrap();
}

#[test]
fn call_passes_registers_and_stack() {
    let args = [
        1i64 as u64,
        2.5f64.to_bits(),
        3,
        4.25f64.to_bits(),
        -5i64 as u64,
        6.125f64.to_bits(),
    ];
    let mut result = CallResult::EMPTY;
    unsafe {
        call(
            pb_test_mixed as *const c_void,
            args.as_ptr(),
            args.len(),
            &mut result,
        )
    };
    assert_eq!(f64::from_bits(result.float), 11.875);
    assert!(result.exception.is_null());
}

/// A stand-in for IL2CPP's throw: raises a C++ exception with hand-made type information.
mod thrower {
    use super::*;
    use windows_sys::Win32::System::Diagnostics::Debug::RaiseException;

    #[repr(C)]
    pub struct Image {
        throw_info: [u32; 4],
        types: [u32; 2],
        catchable: [u32; 2],
        descriptor: [u64; 2],
        name: [u8; 32],
    }

    pub fn image(name: &str) -> &'static Image {
        let mut bytes = [0; 32];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        let offset = |field: usize| field as u32;
        Box::leak(Box::new(Image {
            throw_info: [0, 0, 0, offset(core::mem::offset_of!(Image, types))],
            types: [1, offset(core::mem::offset_of!(Image, catchable))],
            catchable: [0, offset(core::mem::offset_of!(Image, descriptor))],
            descriptor: [0, 0],
            name: bytes,
        }))
    }

    pub unsafe extern "C-unwind" fn throw(object: *mut c_void, image: &'static Image) {
        let wrapper = [object];
        let base = image as *const Image as usize;
        let information = [0x1993_0520, wrapper.as_ptr() as usize, base, base];
        unsafe { RaiseException(0xE06D_7363, 1, 4, information.as_ptr()) };
    }

    /// Has a frame with saved registers and stack arguments between the throw and the catch.
    #[inline(never)]
    pub unsafe extern "C-unwind" fn nested(
        depth: u64,
        image: &'static Image,
        object: *mut c_void,
    ) -> u64 {
        if depth == 0 {
            unsafe { throw(object, image) };
            return 1;
        }
        let below = unsafe { nested(depth - 1, image, object) };
        std::hint::black_box(below) + depth
    }
}

#[test]
fn call_catches_an_il2cpp_exception() {
    let image = thrower::image(".?AUIl2CppExceptionWrapper@@");
    let marker = 0x1234_5678usize as *mut c_void;
    for depth in [0, 1, 7] {
        let args = [depth, image as *const _ as u64, marker as u64, 0];
        let mut result = CallResult::EMPTY;
        unsafe {
            call(
                thrower::nested as *const c_void,
                args.as_ptr(),
                3,
                &mut result,
            )
        };
        assert_eq!(result.exception, marker);
        // The next call through the same path is unaffected.
        unsafe {
            call(
                pb_test_add as *const c_void,
                [4, 5, 0, 0].as_ptr(),
                2,
                &mut result,
            )
        };
        assert_eq!((result.int, result.exception.is_null()), (9, true));
    }
}

static RAISED: AtomicU64 = AtomicU64::new(0);

unsafe extern "C-unwind" fn raise(exception: *mut c_void) {
    RAISED.fetch_add(1, Ordering::Relaxed);
    unsafe { thrower::throw(exception, thrower::image(".?AUIl2CppExceptionWrapper@@")) };
}

unsafe extern "C" fn always_raise(_context: *mut c_void, frame: *mut CallFrame) -> u32 {
    unsafe { (*frame).result_int = 0xABCD };
    OUTCOME_RAISE
}

#[test]
fn dispatcher_can_raise_in_the_caller() {
    let _turn = turn();
    let mut engine = Engine::new(raise as *const c_void);
    let hook = unsafe {
        engine.install(
            pb_test_add as *const c_void,
            core::ptr::null_mut(),
            always_raise,
        )
    }
    .unwrap();
    let mut result = CallResult::EMPTY;
    unsafe {
        call(
            pb_test_add as *const c_void,
            [1, 2, 0, 0].as_ptr(),
            2,
            &mut result,
        )
    };
    assert_eq!(result.exception as usize, 0xABCD);
    assert_eq!(RAISED.load(Ordering::Relaxed), 1);
    unsafe { engine.remove(&hook) }.unwrap();
}

#[test]
fn survives_hooking_while_other_threads_run_the_function() {
    let _turn = turn();
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..6)
            .map(|_| {
                scope.spawn(|| {
                    let mut calls = 0u64;
                    while !stop.load(Ordering::Relaxed) {
                        let value = unsafe { pb_test_rip(1) };
                        assert!(value == 41 || value == 51, "{value}");
                        calls += 1;
                    }
                    calls
                })
            })
            .collect();
        let mut engine = engine();
        for _ in 0..200 {
            let hook = hook(&mut engine, pb_test_rip as *const c_void, Probe::leak(10)).unwrap();
            std::thread::yield_now();
            unsafe { engine.remove(&hook) }.unwrap();
        }
        stop.store(true, Ordering::Relaxed);
        for worker in workers {
            assert!(worker.join().unwrap() > 0);
        }
    });
    assert_eq!(unsafe { pb_test_rip(1) }, 41);
}

/// Threads are suspended wherever they are, so one of them often holds the lock of the heap. If this
/// stops and never ends, something was allocated or freed before they went on.
#[test]
fn survives_hooking_while_other_threads_use_the_heap() {
    let _turn = turn();
    let stop = AtomicBool::new(false);
    std::thread::scope(|scope| {
        for worker in 0..6 {
            let stop = &stop;
            scope.spawn(move || {
                let mut size = 1000 + worker;
                while !stop.load(Ordering::Relaxed) {
                    // Many different sizes, because Windows needs no lock for one that is used often.
                    size = size * 31 % 60_013;
                    std::hint::black_box(vec![0u8; size + 1]);
                }
            });
        }
        let mut engine = engine();
        for _ in 0..500 {
            let hook = hook(&mut engine, pb_test_rip as *const c_void, Probe::leak(10)).unwrap();
            unsafe { engine.remove(&hook) }.unwrap();
        }
        stop.store(true, Ordering::Relaxed);
    });
    assert_eq!(unsafe { pb_test_rip(1) }, 41);
}
