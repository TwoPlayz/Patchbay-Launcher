//! The metadata root: heaps and tables, shared by assemblies and portable PDBs.
//!
//! [`Metadata::validate`] checks every column of every row once. After that, everything built on
//! top can follow a reference without asking again whether it points at something. The accessors
//! still never index unchecked: outside the file they return zero or nothing.

use crate::bytes::Cursor;
use crate::error::{Result, malformed, unsupported};
use crate::schema::{Column, MAX_ROWS, Sizes, StringToken, TABLE_COUNT, Table, Token};
use std::ops::Range;

/// The runtime refuses type names above 1023 bytes, C# all names. A bound keeps files small that
/// point a million rows at the same huge name.
const MAX_NAME: usize = 4096;
/// All signatures (or constants, or attributes) of one table together. Rows may share a blob, so
/// a small file can hold more to decode than its size.
const MAX_BLOBS: usize = 128 << 20;

pub struct Metadata {
    pub file: Vec<u8>,
    strings: Range<usize>,
    user_strings: Range<usize>,
    guids: Range<usize>,
    blobs: Range<usize>,
    /// The `#Pdb` stream.
    pub pdb: Range<usize>,
    sizes: Sizes,
    layouts: [Layout; TABLE_COUNT],
}

#[derive(Clone, Copy, Default)]
struct Layout {
    start: usize,
    row_size: usize,
    columns: [(u8, u8); 9],
}

impl Metadata {
    /// `root` is where the metadata lies in `file`.
    pub fn parse(file: Vec<u8>, root: Range<usize>) -> Result<Self> {
        let data = file
            .get(root.clone())
            .ok_or_else(|| malformed("the metadata lies outside the file"))?;
        let mut cursor = Cursor::new(data, "the metadata header");
        if cursor.u32()? != 0x424a_5342 {
            return Err(cursor.error("has the wrong signature"));
        }
        cursor.bytes(8)?;
        let version_len = cursor.u32()? as usize;
        cursor.bytes(version_len)?;
        cursor.align()?;
        cursor.bytes(2)?;
        let stream_count = cursor.u16()?;

        let (mut tables, mut strings, mut user_strings) = (None, None, None);
        let (mut guids, mut blobs, mut pdb) = (None, None, None);
        for _ in 0..stream_count {
            let offset = cursor.u32()? as usize;
            let size = cursor.u32()? as usize;
            let name_start = cursor.position();
            while cursor.u8()? != 0 {}
            let name = data
                .get(name_start..cursor.position() - 1)
                .unwrap_or_default();
            cursor.align()?;
            let slot = match name {
                b"#~" => &mut tables,
                b"#Strings" => &mut strings,
                b"#US" => &mut user_strings,
                b"#GUID" => &mut guids,
                b"#Blob" => &mut blobs,
                b"#Pdb" => &mut pdb,
                b"#-" => return Err(unsupported("uncompressed metadata")),
                _ => {
                    let name =
                        String::from_utf8_lossy(name.get(..name.len().min(32)).unwrap_or_default());
                    return Err(unsupported(format!("an unknown metadata stream `{name}`")));
                }
            };
            let start = root.start.saturating_add(offset);
            let end = start.saturating_add(size);
            if end > root.end {
                return Err(malformed("a metadata stream lies outside the metadata"));
            }
            if slot.replace(start..end).is_some() {
                return Err(malformed("a metadata stream occurs twice"));
            }
        }

        let tables = tables.ok_or_else(|| malformed("the metadata has no tables"))?;
        let mut metadata = Self {
            strings: strings.unwrap_or_default(),
            user_strings: user_strings.unwrap_or_default(),
            guids: guids.unwrap_or_default(),
            blobs: blobs.unwrap_or_default(),
            pdb: pdb.unwrap_or_default(),
            sizes: Sizes {
                rows: [0; TABLE_COUNT],
                wide_strings: false,
                wide_guids: false,
                wide_blobs: false,
            },
            layouts: [Layout::default(); TABLE_COUNT],
            file,
        };
        metadata.check_heaps()?;
        metadata.read_external_rows()?;
        metadata.read_tables(tables)?;
        Ok(metadata)
    }

    fn check_heaps(&self) -> Result<()> {
        let heap = self.slice(&self.strings);
        if std::str::from_utf8(heap).is_err() {
            return Err(malformed("the name heap is not valid UTF-8"));
        }
        // Position 0 means "empty" to us and is an ordinary position to the runtime.
        if [heap, self.slice(&self.blobs)]
            .iter()
            .any(|heap| heap.first().is_some_and(|&byte| byte != 0))
        {
            return Err(malformed(
                "a metadata heap does not start with an empty entry",
            ));
        }
        if heap.last().is_some_and(|&byte| byte != 0) {
            return Err(malformed("the last name has no end"));
        }
        if heap
            .split(|&byte| byte == 0)
            .any(|name| name.len() > MAX_NAME)
        {
            return Err(malformed("a name is too long"));
        }
        Ok(())
    }

    fn read_tables(&mut self, range: Range<usize>) -> Result<()> {
        let mut cursor = Cursor::new(
            self.file.get(range.clone()).unwrap_or_default(),
            "the table stream",
        );
        cursor.bytes(6)?;
        let heaps = cursor.u8()?;
        cursor.bytes(1)?;
        if heaps & !0x7 != 0 {
            return Err(unsupported("an unknown metadata layout"));
        }
        self.sizes.wide_strings = heaps & 1 != 0;
        self.sizes.wide_guids = heaps & 2 != 0;
        self.sizes.wide_blobs = heaps & 4 != 0;

        let present = cursor.u64()?;
        cursor.bytes(8)?;
        let mut tables = Vec::new();
        for number in (0..64u8).filter(|&number| present >> number & 1 != 0) {
            let table = match Table::from_number(number) {
                Some(table) => table,
                None if matches!(number, 3 | 5 | 7 | 0x13 | 0x16 | 0x1e | 0x1f) => {
                    return Err(unsupported("edit-and-continue metadata"));
                }
                None => return Err(malformed("the table stream contains an unknown table")),
            };
            tables.push((table, cursor.u32()?));
        }
        for &(table, rows) in &tables {
            if rows > MAX_ROWS {
                return Err(malformed(format!("table {table:?} is too long")));
            }
            if let Some(slot) = self.sizes.rows.get_mut(table as usize) {
                *slot = rows;
            }
        }

        // Widths depend on all row counts, so positions can only be worked out now.
        for (table, rows) in tables {
            let mut layout = Layout {
                start: range.start + cursor.position(),
                ..Layout::default()
            };
            for (slot, &column) in layout.columns.iter_mut().zip(table.columns()) {
                let width = self.sizes.width(column);
                *slot = (layout.row_size as u8, width as u8);
                layout.row_size += width;
            }
            cursor
                .bytes((rows as usize).saturating_mul(layout.row_size))
                .map_err(|_| malformed(format!("table {table:?} lies outside the table stream")))?;
            if let Some(slot) = self.layouts.get_mut(table as usize) {
                *slot = layout;
            }
        }
        Ok(())
    }

    /// A separate PDB refers to rows of the assembly. Their number is stored in the `#Pdb` stream.
    fn read_external_rows(&mut self) -> Result<()> {
        if self.pdb.is_empty() {
            return Ok(());
        }
        let mut cursor = Cursor::new(self.slice(&self.pdb), "the PDB header");
        cursor.bytes(24)?;
        let referenced = cursor.u64()?;
        let mut rows = [0; TABLE_COUNT];
        for number in (0..64usize).filter(|&number| referenced >> number & 1 != 0) {
            let count = cursor.u32()?;
            match rows.get_mut(number) {
                Some(slot) if count <= MAX_ROWS => *slot = count,
                _ => return Err(cursor.error("has an invalid list of tables")),
            }
        }
        self.sizes.rows = rows;
        Ok(())
    }

    fn slice(&self, range: &Range<usize>) -> &[u8] {
        self.file.get(range.clone()).unwrap_or_default()
    }

    /// Checks every row of these tables, see the module documentation.
    pub fn validate(&self, tables: impl Iterator<Item = Table>) -> Result<()> {
        for table in tables {
            for (index, &column) in table.columns().iter().enumerate() {
                self.validate_column(table, index, column)?;
            }
            if let Some((column, unique)) = table.sorted_by() {
                // The runtime searches these tables; unsorted, it would find something else than
                // a program that walks through them.
                let mut previous = 0;
                for row in 1..=self.rows(table) {
                    let value = self.value(table, row, column);
                    if value < previous || (unique && value == previous) {
                        return Err(malformed(format!("table {table:?} is not sorted")));
                    }
                    previous = value;
                }
            }
        }
        Ok(())
    }

    fn validate_column(&self, table: Table, index: usize, column: Column) -> Result<()> {
        let mut list_from = 1;
        let mut blobs = 0;
        for row in 1..=self.rows(table) {
            let value = self.value(table, row, index);
            let valid = match column {
                Column::U16 | Column::U32 => true,
                Column::Text => self.text_at(value).is_some(),
                Column::Guid => value as usize <= self.guids.len() / 16,
                Column::Blob => {
                    let blob = self.blob_at(value);
                    blobs += blob.map_or(0, <[u8]>::len);
                    if blobs > MAX_BLOBS {
                        return Err(malformed(format!(
                            "the data of table {table:?} is too long in total"
                        )));
                    }
                    blob.is_some()
                }
                Column::Row(target) => (1..=self.rows(target)).contains(&value),
                Column::RowOrNone(target) => value <= self.rows(target),
                Column::List(target) => {
                    let first = row == 1 && self.rows(target) > 0;
                    let valid = value >= list_from
                        && value <= self.rows(target) + 1
                        // Otherwise the first rows would belong to nobody.
                        && (!first || value == 1);
                    list_from = value;
                    valid
                }
                Column::Coded(coded) => coded
                    .decode(value)
                    .is_some_and(|token| self.contains(token)),
                Column::CodedOrNone(coded) => coded
                    .decode(value)
                    .is_some_and(|token| token.row() == 0 || self.contains(token)),
            };
            if !valid {
                return Err(malformed(format!(
                    "row {row} of table {table:?} points at nothing"
                )));
            }
        }
        Ok(())
    }

    pub fn contains(&self, token: Token) -> bool {
        token
            .table()
            .is_some_and(|table| (1..=self.rows(table)).contains(&token.row()))
    }

    pub fn rows(&self, table: Table) -> u32 {
        self.sizes.rows(table)
    }

    /// Raw content of a column. Rows count from 1.
    pub fn value(&self, table: Table, row: u32, column: usize) -> u32 {
        self.read_value(table, row, column).unwrap_or(0)
    }

    fn read_value(&self, table: Table, row: u32, column: usize) -> Option<u32> {
        let layout = self.layouts.get(table as usize)?;
        let &(offset, width) = layout.columns.get(column)?;
        if row > self.rows(table) {
            return None;
        }
        let start =
            layout.start + row.checked_sub(1)? as usize * layout.row_size + usize::from(offset);
        match *self.file.get(start..start + usize::from(width))? {
            [a, b] => Some(u32::from_le_bytes([a, b, 0, 0])),
            [a, b, c, d] => Some(u32::from_le_bytes([a, b, c, d])),
            _ => None,
        }
    }

    pub fn text(&self, table: Table, row: u32, column: usize) -> &str {
        let bytes = self
            .text_at(self.value(table, row, column))
            .unwrap_or_default();
        let end = bytes
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(bytes.len());
        bytes
            .get(..end)
            .and_then(|bytes| std::str::from_utf8(bytes).ok())
            .unwrap_or_default()
    }

    /// The heap from this offset on. `None` outside of it and in the middle of a character.
    fn text_at(&self, offset: u32) -> Option<&[u8]> {
        let heap = self.slice(&self.strings);
        if offset == 0 {
            return Some(&[]);
        }
        let rest = heap.get(offset as usize..)?;
        let first = rest.first()?;
        (first & 0xc0 != 0x80).then_some(rest)
    }

    pub fn blob(&self, table: Table, row: u32, column: usize) -> &[u8] {
        self.blob_at(self.value(table, row, column))
            .unwrap_or_default()
    }

    pub fn blob_at(&self, offset: u32) -> Option<&[u8]> {
        if offset == 0 {
            return Some(&[]);
        }
        self.sized_at(&self.blobs, offset)
    }

    /// UTF-16 code units, followed by one flag byte.
    pub fn user_string(&self, token: StringToken) -> Option<&[u8]> {
        let offset = token
            .0
            .checked_sub(StringToken::FIRST)
            .filter(|&offset| offset <= MAX_ROWS)?;
        self.sized_at(&self.user_strings, offset)
    }

    fn sized_at(&self, heap: &Range<usize>, offset: u32) -> Option<&[u8]> {
        let mut cursor = Cursor::at(self.slice(heap), offset as usize, "a heap");
        let size = cursor.compressed().ok()? as usize;
        cursor.bytes(size).ok()
    }

    pub fn guid(&self, table: Table, row: u32, column: usize) -> Option<[u8; 16]> {
        let index = self.value(table, row, column).checked_sub(1)? as usize;
        self.slice(&self.guids).as_chunks().0.get(index).copied()
    }

    /// The row a column points at, `None` if it points at nothing.
    pub fn token(&self, table: Table, row: u32, column: usize) -> Option<Token> {
        let value = self.value(table, row, column);
        let token = match *table.columns().get(column)? {
            Column::Row(target) | Column::RowOrNone(target) => Token::new(target, value),
            Column::Coded(coded) | Column::CodedOrNone(coded) => coded.decode(value)?,
            _ => return None,
        };
        (token.row() != 0).then_some(token)
    }

    /// Rows of `target` in the list that starts in this column.
    pub fn list(&self, table: Table, row: u32, column: usize, target: Table) -> Range<u32> {
        let start = self.value(table, row, column);
        let end = if row < self.rows(table) {
            self.value(table, row + 1, column)
        } else {
            self.rows(target) + 1
        };
        start..end
    }

    /// The row whose list contains row `item`.
    pub fn list_owner(&self, table: Table, column: usize, item: u32) -> u32 {
        self.partition_point(table, |row| self.value(table, row, column) <= item) - 1
    }

    /// Rows whose sorted column refers to `token`.
    pub fn rows_of(&self, table: Table, token: Token) -> Range<u32> {
        let Some((column, _)) = table.sorted_by() else {
            return 0..0;
        };
        let value = match table.columns().get(column) {
            Some(Column::Coded(coded)) => coded.encode(token),
            Some(Column::Row(target)) if token.is(*target) => Some(token.row()),
            _ => None,
        };
        let Some(value) = value else { return 0..0 };
        let start = self.partition_point(table, |row| self.value(table, row, column) < value);
        let end = self.partition_point(table, |row| self.value(table, row, column) <= value);
        start..end
    }

    /// The first row for which `before` is false, one past the end if there is none.
    fn partition_point(&self, table: Table, before: impl Fn(u32) -> bool) -> u32 {
        let (mut low, mut high) = (1, self.rows(table) + 1);
        while low < high {
            let middle = low + (high - low) / 2;
            if before(middle) {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low
    }
}
