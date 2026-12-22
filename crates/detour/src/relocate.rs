//! Reads the start of a function and moves it elsewhere without changing its meaning.

use crate::{HookError, JUMP_LEN};
use iced_x86::{
    BlockEncoder, BlockEncoderOptions, Code, Decoder, DecoderOptions, FlowControl, Instruction,
    InstructionBlock, OpKind,
};
use windows_sys::Win32::System::Diagnostics::Debug::RtlLookupFunctionEntry;

/// Longest instruction x64 allows; enough bytes to decode any start.
const READ_LEN: usize = JUMP_LEN + 15;
/// How far to look for branches when the function has no unwind record to tell its length.
const LEAF_SCAN_LEN: usize = 512;

/// The instructions a jump would overwrite.
pub struct Start {
    target: *const u8,
    instructions: Vec<Instruction>,
    len: usize,
    /// The moved code ends in `ret` or `jmp`, so nothing has to jump back.
    ends: bool,
}

pub struct Moved {
    pub code: Vec<u8>,
    /// (offset in the function, offset in `code`) of every moved instruction.
    pub offsets: Vec<(usize, usize)>,
}

impl Start {
    /// # Safety
    /// `target` must point at the first byte of a mapped function.
    pub unsafe fn read(target: *const u8) -> Result<Self, HookError> {
        let bytes = unsafe { core::slice::from_raw_parts(target, READ_LEN) };
        let mut decoder = Decoder::with_ip(64, bytes, target as u64, DecoderOptions::NONE);
        let mut instructions = Vec::with_capacity(JUMP_LEN);
        let (mut len, mut ends) = (0, false);
        while len < JUMP_LEN && !ends {
            let instruction = decoder.decode();
            if instruction.is_invalid() {
                return Err(HookError::CannotMove);
            }
            len += instruction.len();
            ends = matches!(
                instruction.flow_control(),
                FlowControl::Return
                    | FlowControl::UnconditionalBranch
                    | FlowControl::IndirectBranch
            );
            instructions.push(instruction);
        }
        if len < JUMP_LEN {
            // The function ends early. The jump may still use the padding behind it, which
            // compilers fill with int3.
            if bytes[len..JUMP_LEN].iter().any(|&byte| byte != 0xCC) {
                return Err(HookError::TooShort { bytes: len });
            }
        }
        let start = Self {
            target,
            instructions,
            len,
            ends,
        };
        match unsafe { start.branch_into_start() } {
            Some(offset) => Err(HookError::JumpIntoStart { offset }),
            None => Ok(start),
        }
    }

    /// Re-encodes the instructions for `address`, fixing every relative operand, and appends a jump
    /// back to the rest of the function.
    pub fn move_to(&self, address: *const u8) -> Result<Moved, HookError> {
        let mut block = self.instructions.clone();
        if !self.ends {
            let rest = self.target as u64 + self.len as u64;
            block.push(
                Instruction::with_branch(Code::Jmp_rel32_64, rest)
                    .map_err(|_| HookError::CannotMove)?,
            );
        }
        let encoded = BlockEncoder::encode(
            64,
            InstructionBlock::new(&block, address as u64),
            BlockEncoderOptions::RETURN_NEW_INSTRUCTION_OFFSETS,
        )
        .map_err(|_| HookError::CannotMove)?;
        let offsets = self
            .instructions
            .iter()
            .zip(&encoded.new_instruction_offsets)
            .filter(|&(_, &new)| new != u32::MAX)
            .map(|(old, &new)| ((old.ip() - self.target as u64) as usize, new as usize))
            .collect();
        Ok(Moved {
            code: encoded.code_buffer,
            offsets,
        })
    }

    /// Offset of a branch target strictly inside the bytes that will be overwritten.
    unsafe fn branch_into_start(&self) -> Option<usize> {
        let (end, exact) = unsafe { function_end(self.target) };
        let bytes = unsafe { core::slice::from_raw_parts(self.target, end) };
        let begin = self.target as u64;
        let overwritten = begin + 1..begin + JUMP_LEN.max(self.len) as u64;
        let mut decoder = Decoder::with_ip(64, bytes, begin, DecoderOptions::NONE);
        let mut furthest = begin;
        while decoder.can_decode() {
            let instruction = decoder.decode();
            if instruction.is_invalid() {
                break;
            }
            if matches!(
                instruction.op0_kind(),
                OpKind::NearBranch16 | OpKind::NearBranch32 | OpKind::NearBranch64
            ) && instruction.flow_control() != FlowControl::Call
            {
                let to = instruction.near_branch_target();
                // Branches between the moved instructions move with them.
                if overwritten.contains(&to) && instruction.ip() >= begin + self.len as u64 {
                    return Some((to - begin) as usize);
                }
                furthest = furthest.max(to);
            }
            // Without an exact length, stop at the first exit nothing jumps past.
            let exits = matches!(
                instruction.flow_control(),
                FlowControl::Return
                    | FlowControl::UnconditionalBranch
                    | FlowControl::IndirectBranch
            );
            if !exact && exits && instruction.next_ip() > furthest {
                break;
            }
        }
        None
    }
}

/// Length of the function if its unwind record says so, otherwise a readable upper bound.
unsafe fn function_end(target: *const u8) -> (usize, bool) {
    let mut image_base = 0;
    let entry =
        unsafe { RtlLookupFunctionEntry(target as u64, &mut image_base, core::ptr::null_mut()) };
    if !entry.is_null() {
        let entry = unsafe { &*entry };
        if image_base + u64::from(entry.BeginAddress) == target as u64 {
            return ((entry.EndAddress - entry.BeginAddress) as usize, true);
        }
    }
    // Do not read past the end of the page run the function lives in.
    let to_page_end = 0x1000 - (target as usize & 0xFFF);
    (
        if to_page_end < LEAF_SCAN_LEN {
            to_page_end.max(READ_LEN)
        } else {
            LEAF_SCAN_LEN
        },
        false,
    )
}
