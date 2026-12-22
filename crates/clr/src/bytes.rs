//! Reading and writing of little-endian and compressed integers.

use crate::error::{Error, Result, malformed};

/// Walks over a byte slice. Every read is checked; errors name the structure being read.
#[derive(Clone)]
pub struct Cursor<'a> {
    data: &'a [u8],
    position: usize,
    what: &'static str,
}

impl<'a> Cursor<'a> {
    pub fn new(data: &'a [u8], what: &'static str) -> Self {
        Self {
            data,
            position: 0,
            what,
        }
    }

    /// Continues reading at `position`, which may be past the end; the next read then fails.
    pub fn at(data: &'a [u8], position: usize, what: &'static str) -> Self {
        Self {
            data,
            position,
            what,
        }
    }

    pub fn position(&self) -> usize {
        self.position
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.position)
    }

    pub fn is_empty(&self) -> bool {
        self.remaining() == 0
    }

    pub fn error(&self, problem: &str) -> Error {
        malformed(format!("{} {problem}", self.what))
    }

    pub fn bytes(&mut self, count: usize) -> Result<&'a [u8]> {
        let bytes = self
            .position
            .checked_add(count)
            .and_then(|end| self.data.get(self.position..end))
            .ok_or_else(|| self.error("ends too early"))?;
        self.position += count;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let bytes = self.bytes(N)?;
        bytes.try_into().map_err(|_| self.error("ends too early"))
    }

    pub fn u8(&mut self) -> Result<u8> {
        self.array::<1>().map(u8::from_le_bytes)
    }

    pub fn u16(&mut self) -> Result<u16> {
        self.array().map(u16::from_le_bytes)
    }

    pub fn u32(&mut self) -> Result<u32> {
        self.array().map(u32::from_le_bytes)
    }

    pub fn u64(&mut self) -> Result<u64> {
        self.array().map(u64::from_le_bytes)
    }

    pub fn peek(&self) -> Option<u8> {
        self.data.get(self.position).copied()
    }

    /// Skips to a multiple of four, counted from the start of the slice.
    pub fn align(&mut self) -> Result<()> {
        self.bytes(self.position.wrapping_neg() % 4).map(|_| ())
    }

    /// Compressed unsigned integer, ECMA-335 II.23.2.
    pub fn compressed(&mut self) -> Result<u32> {
        let first = u32::from(self.u8()?);
        if first & 0x80 == 0 {
            Ok(first)
        } else if first & 0x40 == 0 {
            Ok((first & 0x3f) << 8 | u32::from(self.u8()?))
        } else if first & 0x20 == 0 {
            let [b, c, d] = self.array()?;
            Ok(u32::from_be_bytes([first as u8 & 0x1f, b, c, d]))
        } else {
            Err(self.error("contains an invalid compressed number"))
        }
    }

    /// Compressed signed integer: rotated by one bit, so the sign is the lowest bit.
    pub fn compressed_signed(&mut self) -> Result<i32> {
        let start = self.position;
        let raw = self.compressed()? as i32;
        let sign = match self.position - start {
            1 => 1 << 6,
            2 => 1 << 13,
            _ => 1 << 28,
        };
        Ok(if raw & 1 == 0 {
            raw >> 1
        } else {
            (raw >> 1) - sign
        })
    }

    /// Number of items that follow. Each takes at least one byte, so a larger count is refused
    /// before anything is allocated for it.
    pub fn count(&mut self) -> Result<usize> {
        let count = self.compressed()? as usize;
        if count > self.remaining() {
            return Err(self.error("announces more items than it holds"));
        }
        Ok(count)
    }
}

/// Largest value a compressed unsigned integer can hold.
pub const MAX_COMPRESSED: u32 = 0x1fff_ffff;

pub fn put_compressed(out: &mut Vec<u8>, value: u32) {
    debug_assert!(value <= MAX_COMPRESSED);
    match value {
        0..0x80 => out.push(value as u8),
        0x80..0x4000 => out.extend((value as u16 | 0x8000).to_be_bytes()),
        _ => out.extend((value | 0xc000_0000).to_be_bytes()),
    }
}

pub fn put_compressed_signed(out: &mut Vec<u8>, value: i32) {
    let rotated = |bits: u32| ((value as u32) << 1 | u32::from(value < 0)) & ((1 << bits) - 1);
    match value {
        -0x40..0x40 => out.push(rotated(7) as u8),
        -0x2000..0x2000 => out.extend((rotated(14) as u16 | 0x8000).to_be_bytes()),
        _ => out.extend((rotated(29) | 0xc000_0000).to_be_bytes()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compressed_numbers_match_the_examples_in_the_standard() {
        let unsigned: [(u32, &[u8]); 8] = [
            (0x03, &[0x03]),
            (0x7f, &[0x7f]),
            (0x80, &[0x80, 0x80]),
            (0x2e57, &[0xae, 0x57]),
            (0x3fff, &[0xbf, 0xff]),
            (0x4000, &[0xc0, 0x00, 0x40, 0x00]),
            (0x1fff_ffff, &[0xdf, 0xff, 0xff, 0xff]),
            (0, &[0]),
        ];
        for (value, bytes) in unsigned {
            let mut out = Vec::new();
            put_compressed(&mut out, value);
            assert_eq!(out, bytes);
            assert_eq!(Cursor::new(bytes, "x").compressed(), Ok(value));
        }
        let signed: [(i32, &[u8]); 9] = [
            (3, &[0x06]),
            (-3, &[0x7b]),
            (64, &[0x80, 0x80]),
            (-64, &[0x01]),
            (8192, &[0xc0, 0x00, 0x40, 0x00]),
            (-8192, &[0x80, 0x01]),
            (268435455, &[0xdf, 0xff, 0xff, 0xfe]),
            (-268435456, &[0xc0, 0x00, 0x00, 0x01]),
            (0, &[0]),
        ];
        for (value, bytes) in signed {
            let mut out = Vec::new();
            put_compressed_signed(&mut out, value);
            assert_eq!(out, bytes, "{value}");
            assert_eq!(Cursor::new(bytes, "x").compressed_signed(), Ok(value));
        }
    }

    #[test]
    fn reading_past_the_end_names_the_structure() {
        let error = Cursor::new(&[1], "the thing").u32().unwrap_err();
        assert_eq!(
            error.to_string(),
            "the file is damaged: the thing ends too early"
        );
        assert!(Cursor::at(&[1], usize::MAX, "x").u8().is_err());
        assert!(Cursor::new(&[0xff], "x").compressed().is_err());
        assert!(Cursor::new(&[5, 1], "x").count().is_err());
    }
}
