//! The way back: which game member a member of `StageTour.dll` stands for.
//!
//! Names and signatures are not enough for this, because several members of the game can look the
//! same in C#. The generated code itself says it exactly.

use patchbay_clr::{Assembly, Constant, Instruction, Method, Opcode, Operand, TypeDef, Value};
use patchbay_gameapi::{GameApi, TypeId};

/// A member of the game type that [`game_type`] returns for the declaring type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameMember {
    /// Position in [`TypeDef::methods`](patchbay_gameapi::TypeDef::methods).
    Method(u32),
    /// Position in [`TypeDef::fields`](patchbay_gameapi::TypeDef::fields).
    Field(u32),
}

/// The game type a type of the bindings stands for.
pub fn game_type(api: &GameApi, ty: &TypeDef) -> Option<TypeId> {
    let attribute = ty.attributes().find(|attribute| {
        attribute
            .type_name()
            .is_ok_and(|name| &*name.name == "Patchbay.Interop.GameTypeAttribute")
    })?;
    let [
        Value::Constant(Constant::I32(assembly)),
        Value::Constant(Constant::I32(index)),
    ] = attribute.values().ok()?.positional[..]
    else {
        return None;
    };
    let assembly = api.assemblies.get(usize::try_from(assembly).ok()?)?;
    let index = u32::try_from(index).ok()?;
    (index < assembly.type_count).then(|| assembly.first_type + index)
}

/// The method a method of the bindings calls, or the field it reads or writes. `None` for methods
/// that only the bindings have, such as the constructor for existing objects.
pub fn game_member(bindings: &Assembly, method: &Method) -> Option<GameMember> {
    let body = method.body().ok()??;
    let mut position = None;
    for instruction in &body.instructions {
        position = small_number(instruction).or(position);
        // The first call after the position is the one that takes it.
        if let (Opcode::Call, Operand::Token(token), Some(position)) =
            (instruction.opcode, &instruction.operand, position)
        {
            let member = bindings.resolve_member(*token).ok()?;
            return match (&*member.declaring_name()?.name, &*member.name) {
                ("Patchbay.Interop.GameCall", "Begin") => Some(GameMember::Method(position)),
                ("Patchbay.Interop.GameField", _) => Some(GameMember::Field(position)),
                _ => None,
            };
        }
    }
    None
}

fn small_number(instruction: &Instruction) -> Option<u32> {
    match (instruction.opcode as u16, &instruction.operand) {
        (_, Operand::I32(value)) => u32::try_from(*value).ok(),
        (code, _) => code
            .checked_sub(Opcode::LdcI40 as u16)
            .filter(|&value| value <= 8)
            .map(u32::from),
    }
}
