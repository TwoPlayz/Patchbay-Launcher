//! The `.pbapi` file: a short header, then the compressed index. The compression is zlib rather than
//! plain deflate because zlib adds a checksum, which finds damage that would still unpack.

use crate::{GameApi, TypeDef};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use std::fmt;
use std::io::{Read, Write};
use std::path::Path;

const MAGIC: &[u8; 5] = b"PBAPI";
/// Changes with every change to the data model.
const VERSION: u8 = 1;
/// Far more than a real index needs; protects against a file that unpacks forever.
const MAX_UNPACKED: u64 = 1 << 30;

#[derive(Debug)]
pub enum ReadError {
    Io(std::io::Error),
    NotAnIndex,
    /// Written by another version of Patchbay. Creating the index again fixes this.
    OtherVersion(u8),
    Damaged,
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "cannot read the game index: {error}"),
            Self::NotAnIndex => write!(f, "the file is not a game index"),
            Self::OtherVersion(version) => write!(
                f,
                "the game index has version {version}, this Patchbay uses version {VERSION}"
            ),
            Self::Damaged => write!(f, "the game index is damaged"),
        }
    }
}

impl std::error::Error for ReadError {}

impl GameApi {
    pub fn to_bytes(&self) -> Vec<u8> {
        let plain = postcard::to_stdvec(self).expect("the index has no unsupported types");
        let mut bytes = MAGIC.to_vec();
        bytes.push(VERSION);
        let mut encoder = ZlibEncoder::new(bytes, Compression::default());
        encoder.write_all(&plain).expect("writing to memory");
        encoder.finish().expect("writing to memory")
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ReadError> {
        let rest = bytes.strip_prefix(MAGIC).ok_or(ReadError::NotAnIndex)?;
        let (&version, packed) = rest.split_first().ok_or(ReadError::Damaged)?;
        if version != VERSION {
            return Err(ReadError::OtherVersion(version));
        }
        let mut plain = Vec::new();
        ZlibDecoder::new(packed)
            .take(MAX_UNPACKED)
            .read_to_end(&mut plain)
            .map_err(|_| ReadError::Damaged)?;
        let api: Self = postcard::from_bytes(&plain).map_err(|_| ReadError::Damaged)?;
        if api.is_consistent() {
            Ok(api)
        } else {
            Err(ReadError::Damaged)
        }
    }

    /// Writes next to the target first, so a crash never leaves half a file behind.
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let partial = path.with_extension("partial");
        std::fs::write(&partial, self.to_bytes())?;
        std::fs::rename(&partial, path)
    }

    pub fn read(path: &Path) -> Result<Self, ReadError> {
        Self::from_bytes(&std::fs::read(path).map_err(ReadError::Io)?)
    }

    /// Whether every id points at something. After this check the rest of the workspace can use
    /// plain indexing, also for an index that was downloaded.
    pub fn is_consistent(&self) -> bool {
        use crate::{Constant, TypeSig};
        let text = |id: &u32| (*id as usize) < self.strings.len();
        let ty = |id: &u32| (*id as usize) < self.types.len();
        let sig = |id: &u32| (*id as usize) < self.signatures.len();
        let hash = |text: &str| text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit());

        hash(&self.build.game_assembly)
            && hash(&self.build.metadata)
            && self.signatures.iter().enumerate().all(|(index, entry)| {
                let earlier = |id: &u32| (*id as usize) < index;
                match entry {
                    TypeSig::Named(id) => ty(id),
                    TypeSig::Generic(id, arguments) => ty(id) && arguments.iter().all(earlier),
                    TypeSig::Array(id)
                    | TypeSig::MultiArray(id, _)
                    | TypeSig::Pointer(id)
                    | TypeSig::ByRef(id) => earlier(id),
                    _ => true,
                }
            })
            && self.assemblies.iter().all(|assembly| {
                let end = assembly.first_type.checked_add(assembly.type_count);
                text(&assembly.name) && end.is_some_and(|end| end as usize <= self.types.len())
            })
            && self.types.iter().all(|def| {
                let method =
                    |id: &Option<u32>| id.is_none_or(|id| (id as usize) < def.methods.len());
                (def.assembly as usize) < self.assemblies.len()
                    && [def.namespace, def.name].iter().all(text)
                    && def.declaring.iter().all(ty)
                    && def.parent.iter().chain(&def.interfaces).all(sig)
                    && def.generics.iter().all(text)
                    && def.fields.iter().all(|field| {
                        let constant = match &field.constant {
                            Some(Constant::Text(id)) => text(id),
                            _ => true,
                        };
                        text(&field.name) && sig(&field.ty) && constant
                    })
                    && def.methods.iter().all(|method| {
                        text(&method.name)
                            && sig(&method.ret)
                            && method.generics.iter().all(text)
                            && method
                                .params
                                .iter()
                                .all(|param| text(&param.name) && sig(&param.ty))
                    })
                    && def.properties.iter().all(|property| {
                        text(&property.name) && method(&property.getter) && method(&property.setter)
                    })
                    && def.events.iter().all(|event| {
                        text(&event.name) && method(&event.add) && method(&event.remove)
                    })
            })
            && self.nesting_ends()
    }

    /// Whether following declaring types always arrives at a type that is not nested. Their order
    /// proves nothing: IL2CPP lists nested types before the type around them.
    fn nesting_ends(&self) -> bool {
        const DEEPEST: usize = 64;
        self.types.iter().all(|def| {
            let outer = |def: &&TypeDef| def.declaring.map(|outer| self.ty(outer));
            std::iter::successors(Some(def), outer)
                .take(DEEPEST + 1)
                .count()
                <= DEEPEST
        })
    }
}
