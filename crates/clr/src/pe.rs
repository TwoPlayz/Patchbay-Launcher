//! The Windows executable around the metadata: headers, sections and the CLI header.

use crate::bytes::Cursor;
use crate::error::{Error, Result, malformed, unsupported};
use std::ops::Range;

pub const CLI_IL_ONLY: u32 = 0x1;
pub const CLI_NATIVE_ENTRY_POINT: u32 = 0x10;

const DEBUG_DIRECTORY: usize = 6;
const CLI_DIRECTORY: usize = 14;

#[derive(Debug, Clone, Copy, Default)]
pub struct Directory {
    pub rva: u32,
    pub size: u32,
}

impl Directory {
    fn read(cursor: &mut Cursor) -> Result<Self> {
        Ok(Self {
            rva: cursor.u32()?,
            size: cursor.u32()?,
        })
    }

    pub fn is_empty(self) -> bool {
        self.rva == 0 || self.size == 0
    }
}

struct Section {
    rva: u32,
    /// Bytes that exist both in memory and in the file.
    size: u32,
    file_offset: u32,
}

pub struct Pe {
    /// `IMAGE_FILE_MACHINE_*`; 0x14c for "any CPU".
    pub machine: u16,
    pub debug: Directory,
    pub cli: CliHeader,
    sections: Vec<Section>,
}

pub struct CliHeader {
    pub metadata: Directory,
    pub flags: u32,
    pub resources: Directory,
    pub vtable_fixups: Directory,
    /// Filled when the file carries code compiled ahead of time ("ReadyToRun").
    pub native_header: Directory,
}

impl Pe {
    pub fn parse(file: &[u8]) -> Result<Self> {
        if !file.starts_with(b"MZ") {
            return Err(Error::NotManaged);
        }
        let header = Cursor::at(file, 0x3c, "the DOS header").u32()? as usize;
        let mut cursor = Cursor::at(file, header, "the PE header");
        if cursor.bytes(4)? != b"PE\0\0" {
            return Err(Error::NotManaged);
        }
        let machine = cursor.u16()?;
        let section_count = cursor.u16()?;
        cursor.bytes(12)?;
        let optional_size = usize::from(cursor.u16()?);
        cursor.bytes(2)?;

        let optional = cursor.bytes(optional_size)?;
        let directories_at = match Cursor::new(optional, "the optional header").u16()? {
            0x10b => 92,
            0x20b => 108,
            _ => return Err(malformed("the optional header has an unknown kind")),
        };
        let mut entries = Cursor::at(optional, directories_at, "the list of data directories");
        let count = entries.u32()?;
        let mut debug = Directory::default();
        let mut cli = Directory::default();
        for index in 0..count.min(16) as usize {
            let directory = Directory::read(&mut entries)?;
            match index {
                DEBUG_DIRECTORY => debug = directory,
                CLI_DIRECTORY => cli = directory,
                _ => {}
            }
        }
        if cli.is_empty() {
            return Err(Error::NotManaged);
        }

        let mut sections = Vec::new();
        let mut free_from = 0;
        for _ in 0..section_count {
            cursor.bytes(8)?;
            let virtual_size = cursor.u32()?;
            let rva = cursor.u32()?;
            let raw_size = cursor.u32()?;
            let file_offset = cursor.u32()?;
            cursor.bytes(16)?;
            // Overlapping sections would let two readers see two different files.
            let end = rva
                .checked_add(virtual_size.max(1))
                .filter(|_| rva >= free_from)
                .ok_or_else(|| malformed("the sections overlap"))?;
            free_from = end;
            if u64::from(file_offset) + u64::from(raw_size) > file.len() as u64 {
                return Err(malformed("a section lies outside the file"));
            }
            sections.push(Section {
                rva,
                size: raw_size.min(virtual_size),
                file_offset,
            });
        }

        let cli = {
            let range = find(&sections, cli, "the CLI header")?;
            let mut cursor = Cursor::new(file.get(range).unwrap_or_default(), "the CLI header");
            if cursor.u32()? < 72 {
                return Err(malformed("the CLI header is too short"));
            }
            cursor.bytes(4)?;
            let metadata = Directory::read(&mut cursor)?;
            let flags = cursor.u32()?;
            cursor.bytes(4)?;
            let resources = Directory::read(&mut cursor)?;
            cursor.bytes(16)?;
            let vtable_fixups = Directory::read(&mut cursor)?;
            cursor.bytes(8)?;
            let native_header = Directory::read(&mut cursor)?;
            CliHeader {
                metadata,
                flags,
                resources,
                vtable_fixups,
                native_header,
            }
        };
        Ok(Self {
            machine,
            debug,
            cli,
            sections,
        })
    }

    /// Where the directory's bytes are in the file.
    pub fn range(&self, directory: Directory, what: &str) -> Result<Range<usize>> {
        find(&self.sections, directory, what)
    }

    /// From this address to the end of its section, for structures that carry their own length.
    pub fn range_from(&self, rva: u32, what: &str) -> Result<Range<usize>> {
        let rest = self
            .sections
            .iter()
            .find_map(|section| {
                let inside = rva.checked_sub(section.rva)?;
                section.size.checked_sub(inside)
            })
            .unwrap_or(0);
        self.range(
            Directory {
                rva,
                size: rest.max(1),
            },
            what,
        )
    }

    /// Why the file would run native code that nobody can check, if it does.
    pub fn native_code(&self) -> Option<&'static str> {
        let cli = &self.cli;
        if !cli.native_header.is_empty() {
            Some("it contains precompiled native code")
        } else if cli.flags & CLI_NATIVE_ENTRY_POINT != 0 {
            Some("it has a native entry point")
        } else if !cli.vtable_fixups.is_empty() {
            Some("it exports native functions")
        } else if cli.flags & CLI_IL_ONLY == 0 {
            Some("it mixes .NET and native code")
        } else {
            None
        }
    }
}

fn find(sections: &[Section], directory: Directory, what: &str) -> Result<Range<usize>> {
    sections
        .iter()
        .find_map(|section| {
            let inside = directory.rva.checked_sub(section.rva)?;
            (inside < section.size && directory.size <= section.size - inside).then(|| {
                let start = section.file_offset as usize + inside as usize;
                start..start + directory.size as usize
            })
        })
        .ok_or_else(|| malformed(format!("{what} lies outside the file")))
}

/// An entry of the debug directory that says where to find line numbers.
pub enum DebugEntry {
    /// Identifies the matching PDB: a GUID and the time stamp.
    CodeView {
        guid: [u8; 16],
        stamp: u32,
        path: String,
    },
    /// A whole PDB inside the DLL, still compressed.
    EmbeddedPdb { data: Range<usize> },
}

const DEBUG_CODE_VIEW: u32 = 2;
const DEBUG_EMBEDDED_PDB: u32 = 17;

impl Pe {
    pub fn debug_entries(&self, file: &[u8]) -> Result<Vec<DebugEntry>> {
        const WHAT: &str = "the debug directory";
        let mut found = Vec::new();
        if self.debug.is_empty() {
            return Ok(found);
        }
        let range = self.range(self.debug, WHAT)?;
        let mut cursor = Cursor::new(file.get(range).unwrap_or_default(), WHAT);
        while cursor.remaining() >= 28 {
            cursor.bytes(4)?;
            let stamp = cursor.u32()?;
            cursor.bytes(4)?;
            let kind = cursor.u32()?;
            let size = cursor.u32()? as usize;
            cursor.bytes(4)?;
            let start = cursor.u32()? as usize;
            let data = start..start.saturating_add(size);
            match kind {
                DEBUG_CODE_VIEW => {
                    let bytes = file
                        .get(data)
                        .ok_or_else(|| cursor.error("lies outside the file"))?;
                    let mut entry = Cursor::new(bytes, "the reference to the PDB");
                    if entry.bytes(4)? != b"RSDS" {
                        return Err(unsupported("an old kind of debug information"));
                    }
                    let mut guid = [0; 16];
                    guid.copy_from_slice(entry.bytes(16)?);
                    entry.bytes(4)?;
                    let path = entry.bytes(entry.remaining())?;
                    let path = path.split(|&byte| byte == 0).next().unwrap_or_default();
                    let path = String::from_utf8_lossy(path).into_owned();
                    found.push(DebugEntry::CodeView { guid, stamp, path });
                }
                DEBUG_EMBEDDED_PDB => {
                    if file.get(data.clone()).is_none() {
                        return Err(cursor.error("lies outside the file"));
                    }
                    found.push(DebugEntry::EmbeddedPdb { data });
                }
                _ => {}
            }
        }
        Ok(found)
    }
}
