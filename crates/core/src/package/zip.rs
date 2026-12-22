//! The strict zip subset packages use.
//!
//! General zip libraries accept archives that different programs read differently: two entries with
//! one name, data hidden between entries, sizes that contradict each other. A reviewer could then
//! see other files than the player gets. So packages have exactly one possible reading: entries
//! follow each other without gaps, both headers of an entry agree, and nothing else is in the file.
//! Every zip program can still open them.

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};

const LOCAL: u32 = 0x0403_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const END: u32 = 0x0605_4b50;
const LOCAL_SIZE: u64 = 30;
const CENTRAL_SIZE: usize = 46;
const END_SIZE: u64 = 22;
/// The name is UTF-8.
const UTF8: u16 = 0x800;
const STORED: u16 = 0;
const DEFLATED: u16 = 8;
/// 1980-01-01, the zero of zip. A real time would make every package of the same files different.
const DATE: u16 = 0x21;

pub struct Entry {
    pub name: String,
    pub size: u64,
    /// Marked as a link, device or folder instead of an ordinary file.
    pub special: bool,
    method: u16,
    crc: u32,
    packed_size: u64,
    data_start: u64,
}

/// Fields that appear in both headers of an entry, in this order.
#[derive(PartialEq, Eq)]
struct Common {
    flags: u16,
    method: u16,
    crc: u32,
    packed_size: u32,
    size: u32,
    name_len: u16,
    extra_len: u16,
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

impl Common {
    /// `at` is where the flags are.
    fn read(bytes: &[u8], at: usize) -> Self {
        Self {
            flags: u16_at(bytes, at),
            method: u16_at(bytes, at + 2),
            // Four bytes of time and date in between are ignored.
            crc: u32_at(bytes, at + 8),
            packed_size: u32_at(bytes, at + 12),
            size: u32_at(bytes, at + 16),
            name_len: u16_at(bytes, at + 20),
            extra_len: u16_at(bytes, at + 22),
        }
    }
}

fn damaged(problem: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, problem.to_owned())
}

/// Reads the list of entries. The caller checks names and sizes; nothing is unpacked here.
pub fn read_entries(file: &mut File, max_entries: usize) -> io::Result<Vec<Entry>> {
    let len = file.metadata()?.len();
    let end_start = len
        .checked_sub(END_SIZE)
        .ok_or_else(|| damaged("it is too short"))?;
    let mut end = [0; END_SIZE as usize];
    file.seek(SeekFrom::Start(end_start))?;
    file.read_exact(&mut end)?;
    if u32_at(&end, 0) != END || u16_at(&end, 20) != 0 {
        return Err(damaged("it is not a zip archive, or was cut off"));
    }
    let count = u16_at(&end, 10) as usize;
    let list_size = u32_at(&end, 12) as usize;
    let list_start = u64::from(u32_at(&end, 16));
    let single_disk = u32_at(&end, 4) == 0 && u16_at(&end, 8) as usize == count;
    if !single_disk || list_start + list_size as u64 != end_start {
        return Err(damaged("its table of contents is inconsistent"));
    }
    if count > max_entries {
        return Err(damaged(&format!(
            "it has {count} files, at most {max_entries} are possible"
        )));
    }
    // Names are limited to 64 KiB each by the format, so bound the table before reading it.
    if list_size > count * (CENTRAL_SIZE + 1024) {
        return Err(damaged("its table of contents is too large"));
    }

    let mut list = vec![0; list_size];
    file.seek(SeekFrom::Start(list_start))?;
    file.read_exact(&mut list)?;
    let mut entries = Vec::with_capacity(count);
    let (mut rest, mut expected_start) = (list.as_slice(), 0u64);
    for _ in 0..count {
        if rest.len() < CENTRAL_SIZE || u32_at(rest, 0) != CENTRAL {
            return Err(damaged("its table of contents is damaged"));
        }
        let common = Common::read(rest, 8);
        let (comment_len, disk) = (u16_at(rest, 32), u16_at(rest, 34));
        let (made_by, attributes) = (rest[5], u32_at(rest, 38));
        let start = u64::from(u32_at(rest, 42));
        if common.flags & !UTF8 != 0
            || !matches!(common.method, STORED | DEFLATED)
            || common.extra_len != 0
            || comment_len != 0
            || disk != 0
        {
            return Err(damaged("it uses zip features packages must not use"));
        }
        let name_end = CENTRAL_SIZE + common.name_len as usize;
        let name = rest
            .get(CENTRAL_SIZE..name_end)
            .ok_or_else(|| damaged("a name is cut off"))?;
        if start != expected_start {
            return Err(damaged("there is something between its files"));
        }

        let mut local = vec![0; LOCAL_SIZE as usize + name.len()];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut local)?;
        let agrees = u32_at(&local, 0) == LOCAL
            && Common::read(&local, 6) == common
            && &local[LOCAL_SIZE as usize..] == name;
        if !agrees {
            return Err(damaged(
                "the two descriptions of a file contradict each other",
            ));
        }
        let data_start = start + local.len() as u64;
        expected_start = data_start + u64::from(common.packed_size);
        if common.method == STORED && common.packed_size != common.size {
            return Err(damaged("the size of a file is wrong"));
        }
        let name = std::str::from_utf8(name).map_err(|_| damaged("a name is not UTF-8"))?;
        if !name.is_ascii() && common.flags & UTF8 == 0 {
            return Err(damaged("a name is not marked as UTF-8"));
        }
        // System 3 is Unix; the upper half of the attributes is then the file mode.
        let mode = if made_by == 3 { attributes >> 16 } else { 0 };
        let ordinary_mode = matches!(mode & 0o170_000, 0 | 0o100_000);
        let ordinary_attributes = attributes & 0x450 == 0; // folder, device, reparse point
        entries.push(Entry {
            name: name.to_owned(),
            size: u64::from(common.size),
            special: !ordinary_mode || !ordinary_attributes,
            method: common.method,
            crc: common.crc,
            packed_size: u64::from(common.packed_size),
            data_start,
        });
        rest = &rest[name_end..];
    }
    if !rest.is_empty() || expected_start != list_start {
        return Err(damaged("there is something between its files"));
    }
    Ok(entries)
}

/// Unpacks one file. Never returns more than the entry promised, whatever the data contains.
pub fn read_file(file: &mut File, entry: &Entry) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(entry.data_start))?;
    let mut packed = file.take(entry.packed_size);
    let mut content = Vec::new();
    if entry.method == STORED {
        packed.read_to_end(&mut content)?;
    } else {
        let mut decoder = DeflateDecoder::new(packed);
        decoder
            .by_ref()
            .take(entry.size + 1)
            .read_to_end(&mut content)?;
        if decoder.total_in() != entry.packed_size {
            return Err(damaged("a file is larger than it claims"));
        }
    }
    let mut crc = flate2::Crc::new();
    crc.update(&content);
    if content.len() as u64 != entry.size || crc.sum() != entry.crc {
        return Err(damaged("a file is damaged"));
    }
    Ok(content)
}

pub struct Writer<W: Write> {
    out: W,
    position: u32,
    list: Vec<u8>,
    count: u16,
}

impl<W: Write> Writer<W> {
    pub fn new(out: W) -> Self {
        Self {
            out,
            position: 0,
            list: Vec::new(),
            count: 0,
        }
    }

    pub fn add(&mut self, name: &str, content: &[u8]) -> io::Result<()> {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::best());
        encoder.write_all(content)?;
        let packed = encoder.finish()?;
        // Images and audio usually do not get smaller.
        let (method, data) = if packed.len() < content.len() {
            (DEFLATED, &packed[..])
        } else {
            (STORED, content)
        };
        let mut crc = flate2::Crc::new();
        crc.update(content);
        let size = |bytes: &[u8]| {
            u32::try_from(bytes.len()).map_err(|_| damaged("a file is larger than 4 GiB"))
        };

        let mut common = Vec::new();
        for field in [20, UTF8, method, 0, DATE] {
            common.extend(field.to_le_bytes());
        }
        for field in [crc.sum(), size(data)?, size(content)?] {
            common.extend(field.to_le_bytes());
        }
        common.extend((name.len() as u16).to_le_bytes());
        common.extend([0; 2]);

        self.list.extend(CENTRAL.to_le_bytes());
        self.list.extend(20u16.to_le_bytes());
        self.list.extend(&common);
        self.list.extend([0; 10]);
        self.list.extend(self.position.to_le_bytes());
        self.list.extend(name.as_bytes());
        self.count += 1;

        self.write(&LOCAL.to_le_bytes())?;
        self.write(&common)?;
        self.write(name.as_bytes())?;
        self.write(data)
    }

    pub fn finish(mut self) -> io::Result<W> {
        let (start, list) = (self.position, std::mem::take(&mut self.list));
        self.write(&list)?;
        let mut end = END.to_le_bytes().to_vec();
        end.extend([0; 4]);
        end.extend(self.count.to_le_bytes());
        end.extend(self.count.to_le_bytes());
        end.extend((list.len() as u32).to_le_bytes());
        end.extend(start.to_le_bytes());
        end.extend([0; 2]);
        self.write(&end)?;
        Ok(self.out)
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.out.write_all(bytes)?;
        let len = u32::try_from(bytes.len()).ok();
        self.position = len
            .and_then(|len| self.position.checked_add(len))
            .ok_or_else(|| damaged("the package is larger than 4 GiB"))?;
        Ok(())
    }
}
