//! Finds the compiled code of generic methods inside `GameAssembly.dll`.
//!
//! The compiler merges functions with identical machine code, and a plain method can share its code
//! with one instantiation of a generic method, say `List<Song>.get_Count`. Hooking the plain method
//! would then hit the list as well. IL2CPP's interface lists plain methods and generic definitions
//! only, so the instantiations are read from the table the game was linked with:
//! `Il2CppCodeRegistration`.
//!
//! No symbol points at that table. It is recognised by its shape: near its end is the list of code
//! modules, one per assembly, each starting with a name such as `mscorlib.dll`. This reads the file
//! instead of the loaded image, so it can be tried on any build without starting the game.

/// Offsets of the code of all generic instantiations. An address appears once per table entry.
pub fn addresses(dll: &[u8], assemblies: usize) -> Result<Vec<u32>, String> {
    let image = Image::parse(dll).ok_or("GameAssembly.dll is not a valid 64-bit library")?;
    let mut found = image
        .pointers_after_count(assemblies as u32)
        .filter(|&(_, modules)| image.is_module_list(modules, assemblies))
        .filter_map(|(end, _)| image.generic_code_before(end));
    match (found.next(), found.next()) {
        (Some(code), None) => Ok(code),
        (None, _) => Err("the table of generic code was not found in GameAssembly.dll".to_owned()),
        (Some(_), Some(_)) => Err("GameAssembly.dll has two tables of generic code".to_owned()),
    }
}

struct Image<'a> {
    file: &'a [u8],
    /// Address the linker assumed. Pointers in the file are based on it.
    base: u64,
    sections: Vec<Section>,
}

struct Section {
    start: u64,
    size: u64,
    file_offset: usize,
    is_code: bool,
}

impl<'a> Image<'a> {
    fn parse(file: &'a [u8]) -> Option<Self> {
        const EXECUTABLE: u32 = 0x2000_0000;
        let word = |at: usize| Some(u16::from_le_bytes(file.get(at..at + 2)?.try_into().ok()?));
        let long = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
        let header = long(0x3c)? as usize;
        let optional = header + 24;
        if !file.starts_with(b"MZ") || long(header)? != 0x4550 || word(optional)? != 0x20b {
            return None;
        }
        let base = u64::from_le_bytes(file.get(optional + 24..optional + 32)?.try_into().ok()?);
        let table = optional + usize::from(word(header + 20)?);
        let sections = (0..usize::from(word(header + 6)?))
            .map(|index| {
                let at = table + index * 40;
                Some(Section {
                    start: base + u64::from(long(at + 12)?),
                    size: long(at + 8)?.min(long(at + 16)?).into(),
                    file_offset: long(at + 20)? as usize,
                    is_code: long(at + 36)? & EXECUTABLE != 0,
                })
            })
            .collect::<Option<_>>()?;
        Some(Self {
            file,
            base,
            sections,
        })
    }

    fn section(&self, address: u64) -> Option<&Section> {
        self.sections
            .iter()
            .find(|part| address.wrapping_sub(part.start) < part.size)
    }

    /// Everything from this address to the end of its section, as far as it is in the file.
    fn bytes(&self, address: u64) -> Option<&'a [u8]> {
        let section = self.section(address)?;
        let start = section.file_offset + (address - section.start) as usize;
        let end = section.file_offset + section.size as usize;
        self.file.get(start..end)
    }

    fn long(&self, address: u64) -> Option<u64> {
        Some(u64::from_le_bytes(
            self.bytes(address)?.first_chunk().copied()?,
        ))
    }

    /// Every place in the data sections that holds this count followed by a pointer.
    fn pointers_after_count(&self, count: u32) -> impl Iterator<Item = (u64, u64)> {
        self.sections
            .iter()
            .filter(|part| !part.is_code)
            .flat_map(move |part| {
                let words = self.bytes(part.start).unwrap_or(&[]).as_chunks::<8>().0;
                words
                    .windows(2)
                    .enumerate()
                    .filter_map(move |(index, pair)| {
                        let [first, second] = [pair[0], pair[1]].map(u64::from_le_bytes);
                        (first == u64::from(count))
                            .then_some((part.start + index as u64 * 8, second))
                    })
            })
    }

    fn is_module_list(&self, modules: u64, count: usize) -> bool {
        let names: Option<Vec<_>> = (0..count as u64)
            .map(|index| self.module_name(self.long(modules + index * 8)?))
            .collect();
        // Not all of them: IL2CPP adds a module called `__Generated`.
        names.is_some_and(|names| names.iter().any(|name| name.ends_with(b".dll")))
    }

    fn module_name(&self, module: u64) -> Option<&'a [u8]> {
        let name = self.bytes(self.long(module)?)?;
        let name = &name[..name.iter().take(260).position(|&byte| byte == 0)?];
        (!name.is_empty() && name.iter().all(|byte| (b' '..=b'~').contains(byte))).then_some(name)
    }

    /// The registration starts with these pairs of count and pointer, always about code:
    /// P/Invoke callbacks, generic methods (with a second list of unknown length), invokers. Then
    /// come a few pairs that differ between Unity versions, then the modules.
    fn generic_code_before(&self, modules: u64) -> Option<Vec<u32>> {
        (8..=24).map(|words| modules - words * 8).find_map(|start| {
            self.code_list(start, start + 8)?;
            let generic = self.code_list(start + 16, start + 24)?;
            self.bytes(self.long(start + 32)?)?;
            let invokers = self.code_list(start + 40, start + 48)?;
            (!generic.is_empty() && !invokers.is_empty()).then_some(generic)
        })
    }

    /// Reads a list of function pointers, or `None` if something in it is not a function.
    fn code_list(&self, count: u64, list: u64) -> Option<Vec<u32>> {
        let count = usize::try_from(self.long(count)?).ok()?;
        if count == 0 {
            return Some(Vec::new());
        }
        let pointers = self
            .bytes(self.long(list)?)?
            .as_chunks::<8>()
            .0
            .get(..count)?;
        let pointers = pointers.iter().map(|pointer| u64::from_le_bytes(*pointer));
        pointers
            .filter(|&pointer| pointer != 0)
            .map(|pointer| {
                self.section(pointer)?
                    .is_code
                    .then_some(pointer.wrapping_sub(self.base) as u32)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: u64 = 0x1_8000_0000;
    const CODE: u64 = BASE + 0x1000;
    const DATA: u64 = BASE + 0x2000;

    /// A library with one code and one data section. `data` starts at [`DATA`].
    fn library(data: &[u64]) -> Vec<u8> {
        let mut file = vec![0; 0x400];
        let mut put = |at: usize, bytes: &[u8]| file[at..at + bytes.len()].copy_from_slice(bytes);
        put(0, b"MZ");
        put(0x3c, &0x80u32.to_le_bytes());
        put(0x80, b"PE\0\0");
        put(0x86, &2u16.to_le_bytes());
        put(0x94, &0xf0u16.to_le_bytes());
        put(0x98, &0x20bu16.to_le_bytes());
        put(0xb0, &BASE.to_le_bytes());
        for (at, size, start, offset, flags) in [
            (0x188, 0x200, 0x1000, 0x400, 0x6000_0020),
            (0x1b0, 0x1000, 0x2000, 0x600, 0x4000_0040u32),
        ] {
            for (index, value) in [size, start, size, offset].into_iter().enumerate() {
                put(at + 8 + index * 4, &u32::to_le_bytes(value));
            }
            put(at + 36, &flags.to_le_bytes());
        }
        file.resize(0x600, 0xcc);
        file.extend(data.iter().flat_map(|word| word.to_le_bytes()));
        file.resize(0x1600, 0);
        file
    }

    /// Two modules, then a registration with `extra` further pairs, as different Unity versions
    /// have.
    fn registration(extra: usize) -> Vec<u64> {
        let word = |index: u64| DATA + index * 8;
        let mut data = vec![
            u64::from_le_bytes(*b"game.dll"),
            0,
            u64::from_le_bytes(*b"__Gen\0\0\0"),
            word(0), // 3: first module
            word(2), // 4: second module
            word(3), // 5: list of modules
            word(4),
            CODE + 0x10, // 7: generic code
            CODE + 0x20,
            CODE + 0x10,
            0,
            CODE + 0x30, // 11: adjustor thunks, then something else
            word(0),
            CODE + 0x40, // 13: invokers
            0,
        ];
        data.extend([0, 0, 4, word(7), word(11), 1, word(13)]);
        data.extend((0..extra).flat_map(|_| [0, 0]));
        data.extend([2, word(5)]);
        data
    }

    #[test]
    fn finds_the_generic_code_in_every_known_layout() {
        for extra in 3..=5 {
            assert_eq!(
                addresses(&library(&registration(extra)), 2).unwrap(),
                [0x1010, 0x1020, 0x1010],
                "{extra} further pairs"
            );
        }
    }

    #[test]
    fn another_number_of_assemblies_does_not_match() {
        assert!(
            addresses(&library(&registration(4)), 3)
                .unwrap_err()
                .contains("not found")
        );
    }

    #[test]
    fn a_list_that_points_outside_the_code_does_not_match() {
        let mut data = registration(4);
        data[8] = DATA;
        assert!(
            addresses(&library(&data), 2)
                .unwrap_err()
                .contains("not found")
        );
    }

    #[test]
    fn damaged_files_are_refused() {
        let file = library(&registration(4));
        assert!(addresses(b"MZ", 2).is_err());
        for len in (0..file.len()).step_by(7) {
            let _ = addresses(&file[..len], 2);
        }
        assert!(addresses(&file[..0x700], 2).is_err());
    }
}
