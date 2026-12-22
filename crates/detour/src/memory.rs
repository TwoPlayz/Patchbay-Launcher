//! Executable memory close enough to a function to be reached with a 32-bit jump.
//!
//! Memory comes in 64 KiB regions, cut into fixed slots. Each slot holds one entry stub and one
//! trampoline. All stubs have the same prologue, so one unwind record describes every one of them;
//! it sits in the first slot. Registering it lets crash reporters and the exception machinery walk
//! through a stub.

use crate::stub;
use core::ffi::c_void;
use windows_sys::Win32::System::Diagnostics::Debug::{
    FlushInstructionCache, IMAGE_RUNTIME_FUNCTION_ENTRY, IMAGE_RUNTIME_FUNCTION_ENTRY_0,
    RtlAddFunctionTable,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_FREE, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READ,
    PAGE_EXECUTE_READWRITE, PAGE_READWRITE, VirtualAlloc, VirtualProtect, VirtualQuery,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

const REGION_LEN: usize = 0x10000;
/// Room for one stub, followed by one trampoline.
const SLOT_LEN: usize = 0x100;
pub const STUB_LEN: usize = 0xA0;
pub const TRAMPOLINE_LEN: usize = SLOT_LEN - STUB_LEN;
const SLOTS: usize = REGION_LEN / SLOT_LEN;
/// Slots taken by the unwind record and the function table.
const RESERVED_SLOTS: usize =
    1 + (SLOTS * size_of::<IMAGE_RUNTIME_FUNCTION_ENTRY>()).div_ceil(SLOT_LEN);
/// Stay a little inside the ±2 GiB range so displacements near the ends still fit.
const REACH: usize = 0x7FFF_0000 - REGION_LEN;

#[derive(Default)]
pub struct Regions(Vec<Region>);

struct Region {
    base: *mut u8,
    used: usize,
}

#[derive(Clone, Copy)]
pub struct Slot {
    region: *mut u8,
    base: *mut u8,
}

impl Regions {
    pub fn slot_near(&mut self, target: *const u8) -> Option<Slot> {
        let near = |region: &Region| (region.base as usize).abs_diff(target as usize) < REACH;
        let index = match self.0.iter().position(|r| r.used < SLOTS && near(r)) {
            Some(index) => index,
            None => {
                self.0.push(Region::allocate_near(target)?);
                self.0.len() - 1
            }
        };
        let region = &mut self.0[index];
        let slot = Slot {
            region: region.base,
            base: unsafe { region.base.add(region.used * SLOT_LEN) },
        };
        region.used += 1;
        Some(slot)
    }
}

impl Slot {
    pub fn stub_address(&self) -> *mut u8 {
        self.base
    }

    pub fn trampoline_address(&self) -> *mut u8 {
        unsafe { self.base.add(STUB_LEN) }
    }

    /// Copies both pieces of code into the slot. `None` if one is too long or Windows refuses.
    pub fn write(&self, stub: &[u8], trampoline: &[u8]) -> Option<()> {
        if stub.len() > STUB_LEN || trampoline.len() > TRAMPOLINE_LEN {
            return None;
        }
        let mut previous = 0;
        unsafe {
            // The region stays executable while it is written: other slots may be running.
            let region = self.region as *const c_void;
            if VirtualProtect(region, REGION_LEN, PAGE_EXECUTE_READWRITE, &mut previous) == 0 {
                return None;
            }
            core::ptr::copy_nonoverlapping(stub.as_ptr(), self.stub_address(), stub.len());
            core::ptr::copy_nonoverlapping(
                trampoline.as_ptr(),
                self.trampoline_address(),
                trampoline.len(),
            );
            VirtualProtect(region, REGION_LEN, PAGE_EXECUTE_READ, &mut previous);
            FlushInstructionCache(GetCurrentProcess(), self.base.cast(), SLOT_LEN);
        }
        Some(())
    }
}

impl Region {
    fn allocate_near(target: *const u8) -> Option<Self> {
        let base = reserve_near(target)?;
        let table_offset = SLOT_LEN;
        unsafe {
            // int3 everywhere, so running off the end of anything stops at once.
            core::ptr::write_bytes(base, 0xCC, REGION_LEN);
            core::ptr::copy_nonoverlapping(
                stub::UNWIND_INFO.as_ptr(),
                base,
                stub::UNWIND_INFO.len(),
            );
            let table = base.add(table_offset) as *mut IMAGE_RUNTIME_FUNCTION_ENTRY;
            for index in RESERVED_SLOTS..SLOTS {
                let begin = (index * SLOT_LEN) as u32;
                table
                    .add(index - RESERVED_SLOTS)
                    .write(IMAGE_RUNTIME_FUNCTION_ENTRY {
                        BeginAddress: begin,
                        EndAddress: begin + STUB_LEN as u32,
                        Anonymous: IMAGE_RUNTIME_FUNCTION_ENTRY_0 {
                            UnwindInfoAddress: 0,
                        },
                    });
            }
            let mut previous = 0;
            if VirtualProtect(base.cast(), REGION_LEN, PAGE_EXECUTE_READ, &mut previous) == 0 {
                return None;
            }
            RtlAddFunctionTable(table, (SLOTS - RESERVED_SLOTS) as u32, base as u64);
        }
        Some(Self {
            base,
            used: RESERVED_SLOTS,
        })
    }
}

/// Finds and commits a free region, searching outwards from `target`.
fn reserve_near(target: *const u8) -> Option<*mut u8> {
    let target = target as usize;
    let low = target.saturating_sub(REACH).max(REGION_LEN);
    let high = target.saturating_add(REACH);

    // Below the target first: that is usually the big hole under the loaded modules.
    let mut address = target & !(REGION_LEN - 1);
    while address > low {
        let info = query(address)?;
        let base = info.BaseAddress as usize;
        if info.State == MEM_FREE {
            let end = (base + info.RegionSize).min(address + REGION_LEN) & !(REGION_LEN - 1);
            if end >= base.max(low) + REGION_LEN
                && let Some(memory) = commit(end - REGION_LEN)
            {
                return Some(memory);
            }
        }
        // Step to the end of whatever lies below this region.
        address = base.min(address).checked_sub(1)? & !(REGION_LEN - 1);
    }

    let mut address = target;
    while address < high {
        let info = query(address)?;
        let base = info.BaseAddress as usize;
        let next = base + info.RegionSize;
        if info.State == MEM_FREE {
            let start = base.next_multiple_of(REGION_LEN);
            if start + REGION_LEN <= next.min(high)
                && let Some(memory) = commit(start)
            {
                return Some(memory);
            }
        }
        address = next;
    }
    None
}

fn query(address: usize) -> Option<MEMORY_BASIC_INFORMATION> {
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { core::mem::zeroed() };
    let len = size_of::<MEMORY_BASIC_INFORMATION>();
    (unsafe { VirtualQuery(address as *const c_void, &mut info, len) } != 0).then_some(info)
}

fn commit(address: usize) -> Option<*mut u8> {
    let memory = unsafe {
        VirtualAlloc(
            address as *const c_void,
            REGION_LEN,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_READWRITE,
        )
    };
    (!memory.is_null()).then_some(memory.cast())
}
