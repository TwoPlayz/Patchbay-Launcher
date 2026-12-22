//! Assembles the IL of one method.

use crate::opcode::{Opcode, OperandKind};
use crate::schema::{StringToken, Table, Token};

/// Straight-line IL. Keeps track of the stack, so its maximum depth need not be counted by hand.
///
/// Every method that appends an instruction panics if the opcode takes another kind of operand:
/// that is a bug in the generator, not a matter of its input.
#[derive(Debug, Clone, Default)]
pub struct Code {
    pub(crate) bytes: Vec<u8>,
    /// Where tokens of the assembly's own fields and methods are; their rows are only known at the
    /// end.
    pub(crate) member_tokens: Vec<u32>,
    pub(crate) max_stack: i32,
    pub(crate) underflow: bool,
    stack: i32,
}

impl Code {
    pub fn new() -> Self {
        Self::default()
    }

    /// An instruction without operand.
    pub fn op(&mut self, opcode: Opcode) -> &mut Self {
        self.start(opcode, OperandKind::None);
        self.change_stack(opcode.stack_change().expect("use `ret` or `call`"))
    }

    /// An instruction with a type, a field, or a method that is not called.
    pub fn token(&mut self, opcode: Opcode, token: Token) -> &mut Self {
        let change = opcode.stack_change().expect("use `call`");
        self.put_token(opcode, token);
        self.change_stack(change)
    }

    /// `call`, `callvirt`, `newobj` or `calli`. `pops` includes the object an instance method is
    /// called on, but nothing for `newobj`; `pushes` is false for `void`.
    pub fn call(&mut self, opcode: Opcode, method: Token, pops: u16, pushes: bool) -> &mut Self {
        assert!(
            opcode.stack_change().is_none(),
            "{} is not a call",
            opcode.name()
        );
        self.put_token(opcode, method);
        self.change_stack(-i32::from(pops));
        self.change_stack(i32::from(pushes))
    }

    pub fn ret(&mut self) -> &mut Self {
        self.start(Opcode::Ret, OperandKind::None);
        self.stack = 0;
        self
    }

    pub fn load_arg(&mut self, index: u16) -> &mut Self {
        const SHORT: [Opcode; 4] = [
            Opcode::Ldarg0,
            Opcode::Ldarg1,
            Opcode::Ldarg2,
            Opcode::Ldarg3,
        ];
        self.variable(index, &SHORT, Opcode::LdargS, Opcode::Ldarg)
    }

    pub fn load_arg_address(&mut self, index: u16) -> &mut Self {
        self.variable(index, &[], Opcode::LdargaS, Opcode::Ldarga)
    }

    pub fn store_arg(&mut self, index: u16) -> &mut Self {
        self.variable(index, &[], Opcode::StargS, Opcode::Starg)
    }

    pub fn load_local(&mut self, index: u16) -> &mut Self {
        const SHORT: [Opcode; 4] = [
            Opcode::Ldloc0,
            Opcode::Ldloc1,
            Opcode::Ldloc2,
            Opcode::Ldloc3,
        ];
        self.variable(index, &SHORT, Opcode::LdlocS, Opcode::Ldloc)
    }

    pub fn load_local_address(&mut self, index: u16) -> &mut Self {
        self.variable(index, &[], Opcode::LdlocaS, Opcode::Ldloca)
    }

    pub fn store_local(&mut self, index: u16) -> &mut Self {
        const SHORT: [Opcode; 4] = [
            Opcode::Stloc0,
            Opcode::Stloc1,
            Opcode::Stloc2,
            Opcode::Stloc3,
        ];
        self.variable(index, &SHORT, Opcode::StlocS, Opcode::Stloc)
    }

    /// `ldc.i4` in its shortest form.
    pub fn load_i32(&mut self, value: i32) -> &mut Self {
        const SHORT: [Opcode; 10] = [
            Opcode::LdcI4M1,
            Opcode::LdcI40,
            Opcode::LdcI41,
            Opcode::LdcI42,
            Opcode::LdcI43,
            Opcode::LdcI44,
            Opcode::LdcI45,
            Opcode::LdcI46,
            Opcode::LdcI47,
            Opcode::LdcI48,
        ];
        if let -1..=8 = value {
            return self.op(SHORT[(value + 1) as usize]);
        }
        match i8::try_from(value) {
            Ok(value) => {
                self.start(Opcode::LdcI4S, OperandKind::I8);
                self.bytes.push(value as u8);
            }
            Err(_) => {
                self.start(Opcode::LdcI4, OperandKind::I32);
                self.bytes.extend(value.to_le_bytes());
            }
        }
        self.change_stack(1)
    }

    pub fn load_i64(&mut self, value: i64) -> &mut Self {
        self.start(Opcode::LdcI8, OperandKind::I64);
        self.bytes.extend(value.to_le_bytes());
        self.change_stack(1)
    }

    pub fn load_f32(&mut self, value: f32) -> &mut Self {
        self.start(Opcode::LdcR4, OperandKind::F32);
        self.bytes.extend(value.to_le_bytes());
        self.change_stack(1)
    }

    pub fn load_f64(&mut self, value: f64) -> &mut Self {
        self.start(Opcode::LdcR8, OperandKind::F64);
        self.bytes.extend(value.to_le_bytes());
        self.change_stack(1)
    }

    pub fn load_string(&mut self, text: StringToken) -> &mut Self {
        self.start(Opcode::Ldstr, OperandKind::String);
        self.bytes.extend(text.0.to_le_bytes());
        self.change_stack(1)
    }

    fn variable(&mut self, index: u16, tiny: &[Opcode], short: Opcode, long: Opcode) -> &mut Self {
        if let Some(&opcode) = tiny.get(usize::from(index)) {
            return self.op(opcode);
        }
        match u8::try_from(index) {
            Ok(index) => {
                self.start(short, OperandKind::ShortVariable);
                self.bytes.push(index);
            }
            Err(_) => {
                self.start(long, OperandKind::Variable);
                self.bytes.extend(index.to_le_bytes());
            }
        }
        self.change_stack(short.stack_change().unwrap_or(0))
    }

    fn put_token(&mut self, opcode: Opcode, token: Token) {
        let kind = opcode.operand_kind();
        assert!(
            matches!(
                kind,
                OperandKind::Method
                    | OperandKind::Field
                    | OperandKind::Type
                    | OperandKind::AnyToken
                    | OperandKind::Signature
            ),
            "{} takes no token",
            opcode.name()
        );
        self.start(opcode, kind);
        if token.is(Table::MethodDef) || token.is(Table::Field) {
            self.member_tokens.push(self.bytes.len() as u32);
        }
        self.bytes.extend(token.0.to_le_bytes());
    }

    fn start(&mut self, opcode: Opcode, expected: OperandKind) {
        assert_eq!(
            opcode.operand_kind(),
            expected,
            "operand of {}",
            opcode.name()
        );
        let code = opcode as u16;
        if code >= 0xfe00 {
            self.bytes.extend(code.to_be_bytes());
        } else {
            self.bytes.push(code as u8);
        }
    }

    fn change_stack(&mut self, change: i32) -> &mut Self {
        self.stack += change;
        self.max_stack = self.max_stack.max(self.stack);
        self.underflow |= self.stack < 0;
        self
    }
}
