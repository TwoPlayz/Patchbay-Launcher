//! Writes what is used as text that looks much like C#. `build.rs` reads it.
//!
//! Types have their full names. `T0` is the first type parameter of a type, `M0` that of a method.

use crate::Result;
use crate::uses::{BINDINGS, Uses, definition};
use patchbay_clr::{Assembly, Constant, Field, Method, Token, Type, TypeDef, TypeName, Value};
use std::collections::HashSet;

const VIRTUAL: u16 = 0x40;
const NEW_SLOT: u16 = 0x100;
const PARAM_IN: u16 = 1;
const PARAM_OUT: u16 = 2;

/// `words` are those of the sources. Parameters with other names stay without one: nothing needs it.
pub fn describe(bindings: &Assembly, uses: &Uses, words: &HashSet<&str>) -> Result<String> {
    let mut types: Vec<TypeDef> = uses
        .types
        .iter()
        .filter_map(|&ty| bindings.type_def(ty))
        .collect();
    types.sort_by_key(|ty| ty.full_name());
    let writer = Writer {
        bindings,
        uses,
        words,
    };
    let mut text = format!("\nbuild {}\n", game_build(bindings)?);
    for ty in types {
        let problem = |error| format!("{}: {error}", ty.full_name());
        text += &format!("\n{}\n", writer.head(ty).map_err(problem)?);
        for line in writer.members(ty).map_err(problem)? {
            text += &format!("    {line}\n");
        }
    }
    Ok(text)
}

/// The hashes of the two files of the game the bindings were made from.
fn game_build(bindings: &Assembly) -> Result<String> {
    let build = bindings.attributes(Token::ASSEMBLY).find(|attribute| {
        attribute
            .type_name()
            .is_ok_and(|name| &*name.name == "Patchbay.Interop.GameBuildAttribute")
    });
    let build = build.ok_or("these are no bindings: they do not say of which build")?;
    let values = build.values()?.positional;
    let hashes: Vec<&str> = values.iter().filter_map(Value::as_str).collect();
    Ok(hashes.join(" "))
}

struct Writer<'a> {
    bindings: &'a Assembly,
    uses: &'a Uses,
    words: &'a HashSet<&'a str>,
}

impl Writer<'_> {
    fn head(&self, ty: TypeDef) -> Result<String> {
        let name = ty.full_name();
        if let Some(number) = ty.enum_type() {
            return Ok(format!("enum {name} : {}", show(&number)?));
        }
        if let Some((_, size)) = ty.layout() {
            return Ok(format!("struct {name} size {size}"));
        }
        Ok(if is_delegate(self.bindings, ty)? {
            format!("delegate {name}")
        } else {
            format!("class {name} : {}", show(&self.base(ty)?)?)
        })
    }

    /// The closest class above that is used too, or else the one of Patchbay they all come from.
    fn base(&self, ty: TypeDef) -> Result<Type<TypeName>> {
        let mut base = self.direct_base(ty)?;
        loop {
            let Some(name) = base.name().filter(|name| &*name.assembly == BINDINGS) else {
                return Ok(base);
            };
            let ty = definition(self.bindings, name)?;
            if self.uses.types.contains(&ty.token()) {
                return Ok(base);
            }
            let above = self.direct_base(ty)?;
            base = match &base {
                Type::Generic { arguments, .. } => substitute(&above, arguments),
                _ => above,
            };
        }
    }

    fn direct_base(&self, ty: TypeDef) -> Result<Type<TypeName>> {
        let base = ty.base().ok_or("it has no base")?;
        Ok(self.bindings.resolve_type(base)?)
    }

    fn members(&self, ty: TypeDef) -> Result<Vec<String>> {
        let is_used = |method: &Method| {
            // The runtime finds both methods of a delegate by itself.
            self.uses.members.contains(&method.token()) || method.name() == "Invoke"
        };
        let mut lines = Vec::new();
        let mut accessors = HashSet::new();
        for field in ty.fields() {
            if self.uses.members.contains(&field.token()) {
                lines.push(self.field(ty, &field)?);
            }
        }
        for property in ty.properties() {
            let [getter, setter] =
                [property.getter(), property.setter()].map(|accessor| accessor.filter(is_used));
            if getter.is_none() && setter.is_none() {
                continue;
            }
            let mut kinds = String::new();
            for (accessor, kind) in [(getter, "get"), (setter, "set")] {
                let Some(accessor) = accessor else { continue };
                if accessor.name() != format!("{kind}_{}", property.name()) {
                    return Err(format!("{} has another name", accessor.name()).into());
                }
                accessors.insert(accessor.token());
                kinds += &format!("{kind}; ");
            }
            let signature = property.signature()?;
            let show = |ty| show(&self.bindings.name_type(ty));
            let index = signature
                .params
                .iter()
                .map(show)
                .collect::<Result<Vec<_>>>()?;
            lines.push(format!(
                "{}{} {}{} {{ {kinds}}}",
                if signature.has_this { "" } else { "static " },
                show(&signature.ty)?,
                property.name(),
                if index.is_empty() {
                    String::new()
                } else {
                    format!("[{}]", index.join(", "))
                }
            ));
        }
        for event in ty.events() {
            let (Some(add), Some(remove), Some(delegate)) =
                (event.add(), event.remove(), event.ty())
            else {
                continue;
            };
            if !is_used(&add) && !is_used(&remove) {
                continue;
            }
            accessors.extend([add.token(), remove.token()]);
            lines.push(format!(
                "{}event {} {}",
                if add.is_static() { "static " } else { "" },
                show(&self.bindings.resolve_type(delegate)?)?,
                event.name()
            ));
        }
        for method in ty.methods() {
            if is_used(&method) && !accessors.contains(&method.token()) {
                let is_delegate = is_delegate(self.bindings, ty)?;
                if !is_delegate || method.name() == "Invoke" {
                    lines.push(self.method(&method)?);
                }
            }
        }
        for (_, name) in self
            .uses
            .names
            .iter()
            .filter(|(owner, _)| *owner == ty.token())
        {
            lines.push(format!("nameof {name}"));
        }
        Ok(lines)
    }

    fn field(&self, ty: TypeDef, field: &Field) -> Result<String> {
        let name = field.name();
        let field_type = show(&self.bindings.name_type(&field.signature()?))?;
        Ok(match (field.constant()?, field.offset()) {
            (Some(value), _) if ty.is_enum() => format!("{name} = {}", show_constant(&value)?),
            (Some(value), _) => format!("const {field_type} {name} = {}", show_constant(&value)?),
            (None, Some(offset)) => format!("{field_type} {name} at {offset}"),
            (None, None) => return Err(format!("{name} is no field the bindings have").into()),
        })
    }

    fn method(&self, method: &Method) -> Result<String> {
        let signature = self.bindings.name_method(&method.signature()?);
        let params = signature
            .params
            .iter()
            .zip(1..)
            .map(|(ty, position)| {
                let param = method.params().find(|param| param.sequence() == position);
                let (name, flags) = param.map_or(("", 0), |param| (param.name(), param.flags()));
                let ty = ty.unmodified();
                let mut text = match (ty, flags) {
                    (Type::ByRef(target), PARAM_IN) => format!("in {}", show(target)?),
                    (Type::ByRef(target), PARAM_OUT) => format!("out {}", show(target)?),
                    _ => show(ty)?,
                };
                if self.words.contains(name) {
                    text += &format!(" {name}");
                }
                Ok(text)
            })
            .collect::<Result<Vec<_>>>()?
            .join(", ");
        let name = method.name();
        if name == ".ctor" {
            return Ok(format!("{name}({params})"));
        }
        let generics: Vec<String> = (0..signature.generic_count)
            .map(|index| format!("M{index}"))
            .collect();
        Ok(format!(
            "{}{}{} {name}{}({params})",
            if method.is_static() { "static " } else { "" },
            if method.flags() & (VIRTUAL | NEW_SLOT) == VIRTUAL {
                "override "
            } else {
                ""
            },
            show(&signature.ret)?,
            if generics.is_empty() {
                String::new()
            } else {
                format!("<{}>", generics.join(", "))
            }
        ))
    }
}

fn is_delegate(bindings: &Assembly, ty: TypeDef) -> Result<bool> {
    let Some(base) = ty.base() else {
        return Ok(false);
    };
    let base = bindings.resolve_type(base)?;
    Ok(base
        .name()
        .is_some_and(|name| &*name.name == "System.MulticastDelegate"))
}

fn show(ty: &Type<TypeName>) -> Result<String> {
    Ok(match ty {
        Type::Void => "void".into(),
        Type::Bool => "bool".into(),
        Type::Char => "char".into(),
        Type::I8 => "sbyte".into(),
        Type::U8 => "byte".into(),
        Type::I16 => "short".into(),
        Type::U16 => "ushort".into(),
        Type::I32 => "int".into(),
        Type::U32 => "uint".into(),
        Type::I64 => "long".into(),
        Type::U64 => "ulong".into(),
        Type::F32 => "float".into(),
        Type::F64 => "double".into(),
        Type::IntPtr => "nint".into(),
        Type::UIntPtr => "nuint".into(),
        Type::String => "string".into(),
        Type::Object => "object".into(),
        Type::TypeParam(index) => format!("T{index}"),
        Type::MethodParam(index) => format!("M{index}"),
        Type::ByRef(target) => format!("ref {}", show(target)?),
        Type::Class(name) => show_name(name, false)?,
        Type::Value(name) => show_name(name, true)?,
        Type::Generic {
            value_type,
            name,
            arguments,
        } => {
            let arguments = arguments.iter().map(show).collect::<Result<Vec<_>>>()?;
            format!(
                "{}<{}>",
                show_name(name, *value_type)?,
                arguments.join(", ")
            )
        }
        other => return Err(format!("{other:?} is no type the bindings use").into()),
    })
}

/// For types from outside, the text has to say which are structs.
fn show_name(name: &TypeName, is_value: bool) -> Result<String> {
    Ok(match &*name.assembly {
        BINDINGS => name.to_string(),
        "Patchbay" | "System.Runtime" if is_value => format!("struct {name}"),
        "Patchbay" | "System.Runtime" => name.to_string(),
        other => return Err(format!("the bindings do not refer to {other}").into()),
    })
}

fn show_constant(value: &Constant) -> Result<String> {
    Ok(match value {
        Constant::Bool(value) => value.to_string(),
        Constant::Char(value) => value.to_string(),
        Constant::I8(value) => value.to_string(),
        Constant::U8(value) => value.to_string(),
        Constant::I16(value) => value.to_string(),
        Constant::U16(value) => value.to_string(),
        Constant::I32(value) => value.to_string(),
        Constant::U32(value) => value.to_string(),
        Constant::I64(value) => value.to_string(),
        Constant::U64(value) => value.to_string(),
        Constant::F32(value) => value.to_string(),
        Constant::F64(value) => value.to_string(),
        Constant::String(value) if !value.contains(['\r', '\n']) => value.clone(),
        other => return Err(format!("the text has no form for {other:?}").into()),
    })
}

/// A type from inside a generic type, seen from outside with these arguments.
fn substitute(ty: &Type<TypeName>, arguments: &[Type<TypeName>]) -> Type<TypeName> {
    match ty {
        Type::TypeParam(index) => arguments.get(*index as usize).unwrap_or(ty).clone(),
        Type::Generic {
            value_type,
            name,
            arguments: inner,
        } => Type::Generic {
            value_type: *value_type,
            name: name.clone(),
            arguments: inner.iter().map(|ty| substitute(ty, arguments)).collect(),
        },
        _ => ty.clone(),
    }
}
