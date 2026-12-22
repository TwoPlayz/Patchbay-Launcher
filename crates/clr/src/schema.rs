//! The metadata tables: their columns and how wide each column is. Reader and writer share it.

use std::fmt;

macro_rules! tables {
    ($($name:ident = $number:literal,)*) => {
        /// ECMA-335 II.22, and the portable PDB tables from 0x30 on.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        #[repr(u8)]
        pub enum Table {
            $($name = $number,)*
        }

        impl Table {
            /// In ascending order of their numbers.
            pub const ALL: &[Self] = &[$(Self::$name),*];

            pub fn from_number(number: u8) -> Option<Self> {
                match number {
                    $($number => Some(Self::$name),)*
                    _ => None,
                }
            }
        }
    };
}

tables! {
    Module = 0x00,
    TypeRef = 0x01,
    TypeDef = 0x02,
    Field = 0x04,
    MethodDef = 0x06,
    Param = 0x08,
    InterfaceImpl = 0x09,
    MemberRef = 0x0a,
    Constant = 0x0b,
    CustomAttribute = 0x0c,
    FieldMarshal = 0x0d,
    DeclSecurity = 0x0e,
    ClassLayout = 0x0f,
    FieldLayout = 0x10,
    StandAloneSig = 0x11,
    EventMap = 0x12,
    Event = 0x14,
    PropertyMap = 0x15,
    Property = 0x17,
    MethodSemantics = 0x18,
    MethodImpl = 0x19,
    ModuleRef = 0x1a,
    TypeSpec = 0x1b,
    ImplMap = 0x1c,
    FieldRva = 0x1d,
    Assembly = 0x20,
    AssemblyProcessor = 0x21,
    AssemblyOs = 0x22,
    AssemblyRef = 0x23,
    AssemblyRefProcessor = 0x24,
    AssemblyRefOs = 0x25,
    File = 0x26,
    ExportedType = 0x27,
    ManifestResource = 0x28,
    NestedClass = 0x29,
    GenericParam = 0x2a,
    MethodSpec = 0x2b,
    GenericParamConstraint = 0x2c,
    Document = 0x30,
    MethodDebugInformation = 0x31,
    LocalScope = 0x32,
    LocalVariable = 0x33,
    LocalConstant = 0x34,
    ImportScope = 0x35,
    StateMachineMethod = 0x36,
    CustomDebugInformation = 0x37,
}

/// One more than the highest table number.
pub const TABLE_COUNT: usize = 0x38;
/// Row numbers are the lower 24 bits of a token.
pub const MAX_ROWS: u32 = 0x00ff_ffff;

/// Names one row of one table: the table number in the upper byte, the row (from 1) below. Row 0
/// means "nothing".
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Token(pub u32);

impl Token {
    pub const MODULE: Self = Self::new(Table::Module, 1);
    pub const ASSEMBLY: Self = Self::new(Table::Assembly, 1);

    pub const fn new(table: Table, row: u32) -> Self {
        Self((table as u32) << 24 | (row & MAX_ROWS))
    }

    pub fn table(self) -> Option<Table> {
        Table::from_number((self.0 >> 24) as u8)
    }

    pub const fn row(self) -> u32 {
        self.0 & MAX_ROWS
    }

    pub fn is(self, table: Table) -> bool {
        self.table() == Some(table)
    }
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.table() {
            Some(table) => write!(f, "{table:?}#{}", self.row()),
            None => write!(f, "{:#010x}", self.0),
        }
    }
}

/// Names a text literal, the operand of `ldstr`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StringToken(pub u32);

impl StringToken {
    pub(crate) const FIRST: u32 = 0x7000_0000;
}

/// Roles in the `MethodSemantics` table.
pub const SETTER: u32 = 0x1;
pub const GETTER: u32 = 0x2;
pub const ADD: u32 = 0x8;
pub const REMOVE: u32 = 0x10;

#[derive(Debug, Clone, Copy)]
pub enum Column {
    U16,
    U32,
    /// Offset in `#Strings`.
    Text,
    /// Position in `#GUID`, from 1; 0 is none.
    Guid,
    /// Offset in `#Blob`.
    Blob,
    Row(Table),
    /// Like `Row`, but 0 is allowed.
    RowOrNone(Table),
    /// First row of a list that ends where the list of the next row begins.
    List(Table),
    Coded(&'static Coded),
    /// Like `Coded`, but row 0 is allowed.
    CodedOrNone(&'static Coded),
}

/// A column that can point into several tables; the lowest bits say which one.
#[derive(Debug)]
pub struct Coded {
    pub bits: u32,
    /// `None` marks tags the standard reserves.
    pub tables: &'static [Option<Table>],
}

impl Coded {
    pub fn decode(&self, value: u32) -> Option<Token> {
        let tag = value & ((1 << self.bits) - 1);
        let table = (*self.tables.get(tag as usize)?)?;
        let row = value >> self.bits;
        (row <= MAX_ROWS).then(|| Token::new(table, row))
    }

    pub fn encode(&self, token: Token) -> Option<u32> {
        let table = token.table()?;
        let tag = self.tables.iter().position(|&entry| entry == Some(table))? as u32;
        Some(token.row() << self.bits | tag)
    }
}

macro_rules! coded {
    ($($name:ident: $bits:literal = $($table:tt)|*;)*) => {$(
        pub const $name: Coded = Coded { bits: $bits, tables: &[$(coded!(@ $table)),*] };
    )*};
    (@ _) => { None };
    (@ $table:ident) => { Some(Table::$table) };
}

coded! {
    TYPE_DEF_OR_REF: 2 = TypeDef | TypeRef | TypeSpec;
    HAS_CONSTANT: 2 = Field | Param | Property;
    HAS_CUSTOM_ATTRIBUTE: 5 = MethodDef | Field | TypeRef | TypeDef | Param | InterfaceImpl
        | MemberRef | Module | DeclSecurity | Property | Event | StandAloneSig | ModuleRef
        | TypeSpec | Assembly | AssemblyRef | File | ExportedType | ManifestResource
        | GenericParam | GenericParamConstraint | MethodSpec;
    HAS_FIELD_MARSHAL: 1 = Field | Param;
    HAS_DECL_SECURITY: 2 = TypeDef | MethodDef | Assembly;
    MEMBER_REF_PARENT: 3 = TypeDef | TypeRef | ModuleRef | MethodDef | TypeSpec;
    HAS_SEMANTICS: 1 = Event | Property;
    METHOD_DEF_OR_REF: 1 = MethodDef | MemberRef;
    MEMBER_FORWARDED: 1 = Field | MethodDef;
    IMPLEMENTATION: 2 = File | AssemblyRef | ExportedType;
    CUSTOM_ATTRIBUTE_TYPE: 3 = _ | _ | MethodDef | MemberRef | _;
    RESOLUTION_SCOPE: 2 = Module | ModuleRef | AssemblyRef | TypeRef;
    TYPE_OR_METHOD_DEF: 1 = TypeDef | MethodDef;
    HAS_CUSTOM_DEBUG_INFORMATION: 5 = MethodDef | Field | TypeRef | TypeDef | Param | InterfaceImpl
        | MemberRef | Module | DeclSecurity | Property | Event | StandAloneSig | ModuleRef
        | TypeSpec | Assembly | AssemblyRef | File | ExportedType | ManifestResource
        | GenericParam | GenericParamConstraint | MethodSpec | Document | LocalScope
        | LocalVariable | LocalConstant | ImportScope;
}

impl Table {
    pub fn is_debug(self) -> bool {
        self as u8 >= Self::Document as u8
    }

    pub(crate) fn columns(self) -> &'static [Column] {
        use Column::*;
        use Table::*;
        match self {
            Module => &[U16, Text, Guid, Guid, Guid],
            TypeRef => &[CodedOrNone(&RESOLUTION_SCOPE), Text, Text],
            TypeDef => &[
                U32,
                Text,
                Text,
                CodedOrNone(&TYPE_DEF_OR_REF),
                List(Field),
                List(MethodDef),
            ],
            Field => &[U16, Text, Blob],
            MethodDef => &[U32, U16, U16, Text, Blob, List(Param)],
            Param => &[U16, U16, Text],
            InterfaceImpl => &[Row(TypeDef), Coded(&TYPE_DEF_OR_REF)],
            MemberRef => &[Coded(&MEMBER_REF_PARENT), Text, Blob],
            Constant => &[U16, Coded(&HAS_CONSTANT), Blob],
            CustomAttribute => &[
                Coded(&HAS_CUSTOM_ATTRIBUTE),
                Coded(&CUSTOM_ATTRIBUTE_TYPE),
                Blob,
            ],
            FieldMarshal => &[Coded(&HAS_FIELD_MARSHAL), Blob],
            DeclSecurity => &[U16, Coded(&HAS_DECL_SECURITY), Blob],
            ClassLayout => &[U16, U32, Row(TypeDef)],
            FieldLayout => &[U32, Row(Field)],
            StandAloneSig => &[Blob],
            EventMap => &[Row(TypeDef), List(Event)],
            Event => &[U16, Text, CodedOrNone(&TYPE_DEF_OR_REF)],
            PropertyMap => &[Row(TypeDef), List(Property)],
            Property => &[U16, Text, Blob],
            MethodSemantics => &[U16, Row(MethodDef), Coded(&HAS_SEMANTICS)],
            MethodImpl => &[
                Row(TypeDef),
                Coded(&METHOD_DEF_OR_REF),
                Coded(&METHOD_DEF_OR_REF),
            ],
            ModuleRef => &[Text],
            TypeSpec => &[Blob],
            ImplMap => &[U16, Coded(&MEMBER_FORWARDED), Text, Row(ModuleRef)],
            FieldRva => &[U32, Row(Field)],
            Assembly => &[U32, U16, U16, U16, U16, U32, Blob, Text, Text],
            AssemblyProcessor => &[U32],
            AssemblyOs => &[U32, U32, U32],
            AssemblyRef => &[U16, U16, U16, U16, U32, Blob, Text, Text, Blob],
            AssemblyRefProcessor => &[U32, Row(AssemblyRef)],
            AssemblyRefOs => &[U32, U32, U32, Row(AssemblyRef)],
            File => &[U32, Text, Blob],
            ExportedType => &[U32, U32, Text, Text, CodedOrNone(&IMPLEMENTATION)],
            ManifestResource => &[U32, U32, Text, CodedOrNone(&IMPLEMENTATION)],
            NestedClass => &[Row(TypeDef), Row(TypeDef)],
            GenericParam => &[U16, U16, Coded(&TYPE_OR_METHOD_DEF), Text],
            MethodSpec => &[Coded(&METHOD_DEF_OR_REF), Blob],
            GenericParamConstraint => &[Row(GenericParam), Coded(&TYPE_DEF_OR_REF)],
            Document => &[Blob, Guid, Blob, Guid],
            MethodDebugInformation => &[RowOrNone(Document), Blob],
            LocalScope => &[
                Row(MethodDef),
                RowOrNone(ImportScope),
                List(LocalVariable),
                List(LocalConstant),
                U32,
                U32,
            ],
            LocalVariable => &[U16, U16, Text],
            LocalConstant => &[Text, Blob],
            ImportScope => &[RowOrNone(ImportScope), Blob],
            StateMachineMethod => &[Row(MethodDef), Row(MethodDef)],
            CustomDebugInformation => &[Coded(&HAS_CUSTOM_DEBUG_INFORMATION), Guid, Blob],
        }
    }

    /// The column the table must be sorted by, and whether a value may occur only once.
    pub(crate) fn sorted_by(self) -> Option<(usize, bool)> {
        match self {
            Self::ClassLayout => Some((2, true)),
            Self::Constant => Some((1, true)),
            Self::CustomAttribute => Some((0, false)),
            Self::DeclSecurity => Some((1, false)),
            Self::FieldLayout => Some((1, true)),
            Self::FieldMarshal => Some((0, true)),
            Self::FieldRva => Some((1, true)),
            Self::GenericParam => Some((2, false)),
            Self::GenericParamConstraint => Some((0, false)),
            Self::ImplMap => Some((1, true)),
            Self::InterfaceImpl => Some((0, false)),
            Self::MethodImpl => Some((0, false)),
            Self::MethodSemantics => Some((2, false)),
            Self::NestedClass => Some((0, true)),
            _ => None,
        }
    }
}

/// Everything the width of a column depends on.
pub struct Sizes {
    pub rows: [u32; TABLE_COUNT],
    pub wide_strings: bool,
    pub wide_guids: bool,
    pub wide_blobs: bool,
}

impl Sizes {
    pub fn rows(&self, table: Table) -> u32 {
        self.rows.get(table as usize).copied().unwrap_or(0)
    }

    pub fn width(&self, column: Column) -> usize {
        let wide = match column {
            Column::U16 => false,
            Column::U32 => true,
            Column::Text => self.wide_strings,
            Column::Guid => self.wide_guids,
            Column::Blob => self.wide_blobs,
            Column::Row(table) | Column::RowOrNone(table) | Column::List(table) => {
                self.rows(table) > 0xffff
            }
            Column::Coded(coded) | Column::CodedOrNone(coded) => {
                let limit = 1 << (16 - coded.bits);
                coded
                    .tables
                    .iter()
                    .flatten()
                    .any(|&table| self.rows(table) >= limit)
            }
        };
        if wide { 4 } else { 2 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_is_listed() {
        for pair in Table::ALL.windows(2) {
            assert!(pair[0] < pair[1], "{pair:?}");
        }
        assert_eq!(Table::from_number(0x2b), Some(Table::MethodSpec));
        assert_eq!(Table::from_number(0x03), None);
    }

    #[test]
    fn tokens_survive_coding() {
        let token = Token::new(Table::GenericParam, 77);
        let value = HAS_CUSTOM_ATTRIBUTE.encode(token).unwrap();
        assert_eq!(value, 77 << 5 | 19);
        assert_eq!(HAS_CUSTOM_ATTRIBUTE.decode(value), Some(token));
        assert_eq!(CUSTOM_ATTRIBUTE_TYPE.decode(1 << 3), None);
        assert_eq!(TYPE_DEF_OR_REF.encode(token), None);
    }

    #[test]
    fn columns_grow_when_the_tables_do() {
        let mut sizes = Sizes {
            rows: [0; TABLE_COUNT],
            wide_strings: false,
            wide_guids: false,
            wide_blobs: false,
        };
        sizes.rows[Table::MethodDef as usize] = 0xffff;
        assert_eq!(sizes.width(Column::List(Table::MethodDef)), 2);
        assert_eq!(sizes.width(Column::Coded(&METHOD_DEF_OR_REF)), 4);
        sizes.rows[Table::MethodDef as usize] = 0x7fff;
        assert_eq!(sizes.width(Column::Coded(&METHOD_DEF_OR_REF)), 2);
        assert_eq!(sizes.width(Column::Coded(&HAS_CUSTOM_ATTRIBUTE)), 4);
        sizes.rows[Table::MethodDef as usize] = 0x1_0000;
        assert_eq!(sizes.width(Column::List(Table::MethodDef)), 4);
    }
}
