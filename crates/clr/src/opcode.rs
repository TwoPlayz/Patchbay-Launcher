//! Every IL instruction, ECMA-335 III.

/// What follows an opcode in the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperandKind {
    None,
    I8,
    /// Alignment or check flags of a prefix.
    U8,
    I32,
    I64,
    F32,
    F64,
    /// Number of an argument or local.
    ShortVariable,
    Variable,
    ShortTarget,
    Target,
    Switch,
    Method,
    Field,
    Type,
    /// Type, method or field.
    AnyToken,
    Signature,
    String,
}

macro_rules! opcodes {
    ($($code:literal $name:ident $text:literal $kind:ident $delta:tt;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        #[repr(u16)]
        pub enum Opcode {
            $($name = $code,)*
        }

        impl Opcode {
            /// Two-byte instructions have codes from 0xfe00.
            pub fn from_code(code: u16) -> Option<Self> {
                match code {
                    $($code => Some(Self::$name),)*
                    _ => None,
                }
            }

            /// The name used by `ildasm` and the standard.
            pub fn name(self) -> &'static str {
                match self {
                    $(Self::$name => $text,)*
                }
            }

            pub fn operand_kind(self) -> OperandKind {
                match self {
                    $(Self::$name => OperandKind::$kind,)*
                }
            }

            /// How many more values are on the stack afterwards, `None` if that depends on a
            /// signature.
            pub fn stack_change(self) -> Option<i32> {
                match self {
                    $(Self::$name => opcodes!(@ $delta),)*
                }
            }
        }
    };
    (@ _) => { None };
    (@ $delta:tt) => { Some(opcodes!(@@ $delta)) };
    (@@ ($($delta:tt)*)) => { $($delta)* };
    (@@ $delta:literal) => { $delta };
}

opcodes! {
    0x00 Nop "nop" None 0;
    0x01 Break "break" None 0;
    0x02 Ldarg0 "ldarg.0" None 1;
    0x03 Ldarg1 "ldarg.1" None 1;
    0x04 Ldarg2 "ldarg.2" None 1;
    0x05 Ldarg3 "ldarg.3" None 1;
    0x06 Ldloc0 "ldloc.0" None 1;
    0x07 Ldloc1 "ldloc.1" None 1;
    0x08 Ldloc2 "ldloc.2" None 1;
    0x09 Ldloc3 "ldloc.3" None 1;
    0x0a Stloc0 "stloc.0" None (-1);
    0x0b Stloc1 "stloc.1" None (-1);
    0x0c Stloc2 "stloc.2" None (-1);
    0x0d Stloc3 "stloc.3" None (-1);
    0x0e LdargS "ldarg.s" ShortVariable 1;
    0x0f LdargaS "ldarga.s" ShortVariable 1;
    0x10 StargS "starg.s" ShortVariable (-1);
    0x11 LdlocS "ldloc.s" ShortVariable 1;
    0x12 LdlocaS "ldloca.s" ShortVariable 1;
    0x13 StlocS "stloc.s" ShortVariable (-1);
    0x14 Ldnull "ldnull" None 1;
    0x15 LdcI4M1 "ldc.i4.m1" None 1;
    0x16 LdcI40 "ldc.i4.0" None 1;
    0x17 LdcI41 "ldc.i4.1" None 1;
    0x18 LdcI42 "ldc.i4.2" None 1;
    0x19 LdcI43 "ldc.i4.3" None 1;
    0x1a LdcI44 "ldc.i4.4" None 1;
    0x1b LdcI45 "ldc.i4.5" None 1;
    0x1c LdcI46 "ldc.i4.6" None 1;
    0x1d LdcI47 "ldc.i4.7" None 1;
    0x1e LdcI48 "ldc.i4.8" None 1;
    0x1f LdcI4S "ldc.i4.s" I8 1;
    0x20 LdcI4 "ldc.i4" I32 1;
    0x21 LdcI8 "ldc.i8" I64 1;
    0x22 LdcR4 "ldc.r4" F32 1;
    0x23 LdcR8 "ldc.r8" F64 1;
    0x25 Dup "dup" None 1;
    0x26 Pop "pop" None (-1);
    0x27 Jmp "jmp" Method 0;
    0x28 Call "call" Method _;
    0x29 Calli "calli" Signature _;
    0x2a Ret "ret" None _;
    0x2b BrS "br.s" ShortTarget 0;
    0x2c BrfalseS "brfalse.s" ShortTarget (-1);
    0x2d BrtrueS "brtrue.s" ShortTarget (-1);
    0x2e BeqS "beq.s" ShortTarget (-2);
    0x2f BgeS "bge.s" ShortTarget (-2);
    0x30 BgtS "bgt.s" ShortTarget (-2);
    0x31 BleS "ble.s" ShortTarget (-2);
    0x32 BltS "blt.s" ShortTarget (-2);
    0x33 BneUnS "bne.un.s" ShortTarget (-2);
    0x34 BgeUnS "bge.un.s" ShortTarget (-2);
    0x35 BgtUnS "bgt.un.s" ShortTarget (-2);
    0x36 BleUnS "ble.un.s" ShortTarget (-2);
    0x37 BltUnS "blt.un.s" ShortTarget (-2);
    0x38 Br "br" Target 0;
    0x39 Brfalse "brfalse" Target (-1);
    0x3a Brtrue "brtrue" Target (-1);
    0x3b Beq "beq" Target (-2);
    0x3c Bge "bge" Target (-2);
    0x3d Bgt "bgt" Target (-2);
    0x3e Ble "ble" Target (-2);
    0x3f Blt "blt" Target (-2);
    0x40 BneUn "bne.un" Target (-2);
    0x41 BgeUn "bge.un" Target (-2);
    0x42 BgtUn "bgt.un" Target (-2);
    0x43 BleUn "ble.un" Target (-2);
    0x44 BltUn "blt.un" Target (-2);
    0x45 Switch "switch" Switch (-1);
    0x46 LdindI1 "ldind.i1" None 0;
    0x47 LdindU1 "ldind.u1" None 0;
    0x48 LdindI2 "ldind.i2" None 0;
    0x49 LdindU2 "ldind.u2" None 0;
    0x4a LdindI4 "ldind.i4" None 0;
    0x4b LdindU4 "ldind.u4" None 0;
    0x4c LdindI8 "ldind.i8" None 0;
    0x4d LdindI "ldind.i" None 0;
    0x4e LdindR4 "ldind.r4" None 0;
    0x4f LdindR8 "ldind.r8" None 0;
    0x50 LdindRef "ldind.ref" None 0;
    0x51 StindRef "stind.ref" None (-2);
    0x52 StindI1 "stind.i1" None (-2);
    0x53 StindI2 "stind.i2" None (-2);
    0x54 StindI4 "stind.i4" None (-2);
    0x55 StindI8 "stind.i8" None (-2);
    0x56 StindR4 "stind.r4" None (-2);
    0x57 StindR8 "stind.r8" None (-2);
    0x58 Add "add" None (-1);
    0x59 Sub "sub" None (-1);
    0x5a Mul "mul" None (-1);
    0x5b Div "div" None (-1);
    0x5c DivUn "div.un" None (-1);
    0x5d Rem "rem" None (-1);
    0x5e RemUn "rem.un" None (-1);
    0x5f And "and" None (-1);
    0x60 Or "or" None (-1);
    0x61 Xor "xor" None (-1);
    0x62 Shl "shl" None (-1);
    0x63 Shr "shr" None (-1);
    0x64 ShrUn "shr.un" None (-1);
    0x65 Neg "neg" None 0;
    0x66 Not "not" None 0;
    0x67 ConvI1 "conv.i1" None 0;
    0x68 ConvI2 "conv.i2" None 0;
    0x69 ConvI4 "conv.i4" None 0;
    0x6a ConvI8 "conv.i8" None 0;
    0x6b ConvR4 "conv.r4" None 0;
    0x6c ConvR8 "conv.r8" None 0;
    0x6d ConvU4 "conv.u4" None 0;
    0x6e ConvU8 "conv.u8" None 0;
    0x6f Callvirt "callvirt" Method _;
    0x70 Cpobj "cpobj" Type (-2);
    0x71 Ldobj "ldobj" Type 0;
    0x72 Ldstr "ldstr" String 1;
    0x73 Newobj "newobj" Method _;
    0x74 Castclass "castclass" Type 0;
    0x75 Isinst "isinst" Type 0;
    0x76 ConvRUn "conv.r.un" None 0;
    0x79 Unbox "unbox" Type 0;
    0x7a Throw "throw" None (-1);
    0x7b Ldfld "ldfld" Field 0;
    0x7c Ldflda "ldflda" Field 0;
    0x7d Stfld "stfld" Field (-2);
    0x7e Ldsfld "ldsfld" Field 1;
    0x7f Ldsflda "ldsflda" Field 1;
    0x80 Stsfld "stsfld" Field (-1);
    0x81 Stobj "stobj" Type (-2);
    0x82 ConvOvfI1Un "conv.ovf.i1.un" None 0;
    0x83 ConvOvfI2Un "conv.ovf.i2.un" None 0;
    0x84 ConvOvfI4Un "conv.ovf.i4.un" None 0;
    0x85 ConvOvfI8Un "conv.ovf.i8.un" None 0;
    0x86 ConvOvfU1Un "conv.ovf.u1.un" None 0;
    0x87 ConvOvfU2Un "conv.ovf.u2.un" None 0;
    0x88 ConvOvfU4Un "conv.ovf.u4.un" None 0;
    0x89 ConvOvfU8Un "conv.ovf.u8.un" None 0;
    0x8a ConvOvfIUn "conv.ovf.i.un" None 0;
    0x8b ConvOvfUUn "conv.ovf.u.un" None 0;
    0x8c Box "box" Type 0;
    0x8d Newarr "newarr" Type 0;
    0x8e Ldlen "ldlen" None 0;
    0x8f Ldelema "ldelema" Type (-1);
    0x90 LdelemI1 "ldelem.i1" None (-1);
    0x91 LdelemU1 "ldelem.u1" None (-1);
    0x92 LdelemI2 "ldelem.i2" None (-1);
    0x93 LdelemU2 "ldelem.u2" None (-1);
    0x94 LdelemI4 "ldelem.i4" None (-1);
    0x95 LdelemU4 "ldelem.u4" None (-1);
    0x96 LdelemI8 "ldelem.i8" None (-1);
    0x97 LdelemI "ldelem.i" None (-1);
    0x98 LdelemR4 "ldelem.r4" None (-1);
    0x99 LdelemR8 "ldelem.r8" None (-1);
    0x9a LdelemRef "ldelem.ref" None (-1);
    0x9b StelemI "stelem.i" None (-3);
    0x9c StelemI1 "stelem.i1" None (-3);
    0x9d StelemI2 "stelem.i2" None (-3);
    0x9e StelemI4 "stelem.i4" None (-3);
    0x9f StelemI8 "stelem.i8" None (-3);
    0xa0 StelemR4 "stelem.r4" None (-3);
    0xa1 StelemR8 "stelem.r8" None (-3);
    0xa2 StelemRef "stelem.ref" None (-3);
    0xa3 Ldelem "ldelem" Type (-1);
    0xa4 Stelem "stelem" Type (-3);
    0xa5 UnboxAny "unbox.any" Type 0;
    0xb3 ConvOvfI1 "conv.ovf.i1" None 0;
    0xb4 ConvOvfU1 "conv.ovf.u1" None 0;
    0xb5 ConvOvfI2 "conv.ovf.i2" None 0;
    0xb6 ConvOvfU2 "conv.ovf.u2" None 0;
    0xb7 ConvOvfI4 "conv.ovf.i4" None 0;
    0xb8 ConvOvfU4 "conv.ovf.u4" None 0;
    0xb9 ConvOvfI8 "conv.ovf.i8" None 0;
    0xba ConvOvfU8 "conv.ovf.u8" None 0;
    0xc2 Refanyval "refanyval" Type 0;
    0xc3 Ckfinite "ckfinite" None 0;
    0xc6 Mkrefany "mkrefany" Type 0;
    0xd0 Ldtoken "ldtoken" AnyToken 1;
    0xd1 ConvU2 "conv.u2" None 0;
    0xd2 ConvU1 "conv.u1" None 0;
    0xd3 ConvI "conv.i" None 0;
    0xd4 ConvOvfI "conv.ovf.i" None 0;
    0xd5 ConvOvfU "conv.ovf.u" None 0;
    0xd6 AddOvf "add.ovf" None (-1);
    0xd7 AddOvfUn "add.ovf.un" None (-1);
    0xd8 MulOvf "mul.ovf" None (-1);
    0xd9 MulOvfUn "mul.ovf.un" None (-1);
    0xda SubOvf "sub.ovf" None (-1);
    0xdb SubOvfUn "sub.ovf.un" None (-1);
    0xdc Endfinally "endfinally" None 0;
    0xdd Leave "leave" Target 0;
    0xde LeaveS "leave.s" ShortTarget 0;
    0xdf StindI "stind.i" None (-2);
    0xe0 ConvU "conv.u" None 0;
    0xfe00 Arglist "arglist" None 1;
    0xfe01 Ceq "ceq" None (-1);
    0xfe02 Cgt "cgt" None (-1);
    0xfe03 CgtUn "cgt.un" None (-1);
    0xfe04 Clt "clt" None (-1);
    0xfe05 CltUn "clt.un" None (-1);
    0xfe06 Ldftn "ldftn" Method 1;
    0xfe07 Ldvirtftn "ldvirtftn" Method 0;
    0xfe09 Ldarg "ldarg" Variable 1;
    0xfe0a Ldarga "ldarga" Variable 1;
    0xfe0b Starg "starg" Variable (-1);
    0xfe0c Ldloc "ldloc" Variable 1;
    0xfe0d Ldloca "ldloca" Variable 1;
    0xfe0e Stloc "stloc" Variable (-1);
    0xfe0f Localloc "localloc" None 0;
    0xfe11 Endfilter "endfilter" None (-1);
    0xfe12 Unaligned "unaligned." U8 0;
    0xfe13 Volatile "volatile." None 0;
    0xfe14 Tail "tail." None 0;
    0xfe15 Initobj "initobj" Type (-1);
    0xfe16 Constrained "constrained." Type 0;
    0xfe17 Cpblk "cpblk" None (-3);
    0xfe18 Initblk "initblk" None (-3);
    0xfe19 No "no." U8 0;
    0xfe1a Rethrow "rethrow" None 0;
    0xfe1c Sizeof "sizeof" Type 1;
    0xfe1d Refanytype "refanytype" None 0;
    0xfe1e Readonly "readonly." None 0;
}
