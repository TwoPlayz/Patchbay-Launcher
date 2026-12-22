//! Types with resolved names: comparing them and writing them like C#.

use patchbay_clr::{MethodSig, ReflectionName, Suffix, Type, TypeName};

pub type Ty = Type<TypeName>;
pub type Sig = MethodSig<TypeName>;

/// Types of .NET with a code of their own in signatures.
pub fn primitive(full_name: &str) -> Option<Ty> {
    Some(match full_name.strip_prefix("System.")? {
        "Boolean" => Type::Bool,
        "Char" => Type::Char,
        "SByte" => Type::I8,
        "Byte" => Type::U8,
        "Int16" => Type::I16,
        "UInt16" => Type::U16,
        "Int32" => Type::I32,
        "UInt32" => Type::U32,
        "Int64" => Type::I64,
        "UInt64" => Type::U64,
        "Single" => Type::F32,
        "Double" => Type::F64,
        "IntPtr" => Type::IntPtr,
        "UIntPtr" => Type::UIntPtr,
        "String" => Type::String,
        "Object" => Type::Object,
        "Void" => Type::Void,
        _ => return None,
    })
}

/// The type a text like ``List`1[System.Int32][]`` names. `named` turns the names in it into types.
pub fn from_text(text: &ReflectionName, named: &dyn Fn(&TypeName) -> Ty) -> Option<Ty> {
    let mut ty = named(&text.ty);
    if !text.arguments.is_empty() {
        let arguments = text
            .arguments
            .iter()
            .map(|argument| from_text(argument, named))
            .collect::<Option<_>>()?;
        ty = Type::Generic {
            value_type: false,
            name: ty.name()?.clone(),
            arguments,
        };
    }
    for suffix in &text.suffixes {
        ty = match suffix {
            Suffix::Pointer => Type::pointer(ty),
            Suffix::ByRef => Type::by_ref(ty),
            Suffix::Array(1) => Type::array(ty),
            Suffix::Array(rank) => Type::MultiArray {
                element: Box::new(ty),
                rank: *rank,
                sizes: vec![],
                lower_bounds: vec![],
            },
        };
    }
    Some(ty)
}

/// Puts arguments in the place of the type parameters `!0`, `!1`...
pub fn substitute(ty: &Ty, arguments: &[Ty]) -> Ty {
    replace(ty, &|ty| match ty {
        Type::TypeParam(index) => arguments.get(*index as usize).cloned(),
        _ => None,
    })
}

/// Puts arguments in the place of the parameters of a generic type and those of a generic method, at
/// once: the arguments can contain parameters themselves, which belong to somebody else.
pub fn substitute_all(ty: &Ty, of_type: &[Ty], of_method: &[Ty]) -> Ty {
    replace(ty, &|ty| match ty {
        Type::TypeParam(index) => of_type.get(*index as usize).cloned(),
        Type::MethodParam(index) => of_method.get(*index as usize).cloned(),
        _ => None,
    })
}

/// The type with classes and structs looking alike, for sources that do not tell them apart.
pub fn without_kind(ty: &Ty) -> Ty {
    replace(ty, &|ty| match ty {
        Type::Value(name) => Some(Type::Class(name.clone())),
        Type::Generic {
            name, arguments, ..
        } => Some(Type::Generic {
            value_type: false,
            name: name.clone(),
            arguments: arguments.iter().map(without_kind).collect(),
        }),
        _ => None,
    })
}

/// Rebuilds a type from the outside in. Where `change` returns something, that is used as it is.
fn replace(ty: &Ty, change: &dyn Fn(&Ty) -> Option<Ty>) -> Ty {
    if let Some(changed) = change(ty) {
        return changed;
    }
    let boxed = |ty: &Ty| Box::new(replace(ty, change));
    match ty {
        Type::Array(element) => Type::Array(boxed(element)),
        Type::Pointer(target) => Type::Pointer(boxed(target)),
        Type::ByRef(target) => Type::ByRef(boxed(target)),
        Type::Pinned(target) => Type::Pinned(boxed(target)),
        Type::MultiArray {
            element,
            rank,
            sizes,
            lower_bounds,
        } => Type::MultiArray {
            element: boxed(element),
            rank: *rank,
            sizes: sizes.clone(),
            lower_bounds: lower_bounds.clone(),
        },
        Type::Generic {
            value_type,
            name,
            arguments,
        } => Type::Generic {
            value_type: *value_type,
            name: name.clone(),
            arguments: arguments
                .iter()
                .map(|argument| replace(argument, change))
                .collect(),
        },
        Type::Modified {
            required,
            modifier,
            ty,
        } => Type::Modified {
            required: *required,
            modifier: modifier.clone(),
            ty: boxed(ty),
        },
        other => other.clone(),
    }
}

/// Calls `visit` with every class and struct a type mentions, and whether it says that it is a struct.
pub fn names(ty: &Ty, visit: &mut dyn FnMut(&TypeName, bool)) {
    match ty {
        Type::Class(name) => visit(name, false),
        Type::Value(name) => visit(name, true),
        Type::Generic {
            value_type,
            name,
            arguments,
        } => {
            visit(name, *value_type);
            arguments.iter().for_each(|argument| names(argument, visit));
        }
        Type::Array(inner)
        | Type::Pointer(inner)
        | Type::ByRef(inner)
        | Type::Pinned(inner)
        | Type::MultiArray { element: inner, .. } => names(inner, visit),
        Type::Modified { modifier, ty, .. } => {
            visit(modifier, false);
            names(ty, visit);
        }
        Type::FunctionPointer(signature) => {
            signature
                .params
                .iter()
                .chain([&signature.ret])
                .for_each(|ty| names(ty, visit));
        }
        _ => {}
    }
}

pub fn has_pointer(ty: &Ty) -> bool {
    match ty {
        Type::Pointer(_) | Type::FunctionPointer(_) => true,
        Type::Array(inner)
        | Type::ByRef(inner)
        | Type::Pinned(inner)
        | Type::MultiArray { element: inner, .. }
        | Type::Modified { ty: inner, .. } => has_pointer(inner),
        Type::Generic { arguments, .. } => arguments.iter().any(has_pointer),
        _ => false,
    }
}

/// Whether a method takes or returns a raw address.
pub fn uses_pointers(signature: &Sig) -> bool {
    signature
        .params
        .iter()
        .chain([&signature.ret])
        .any(has_pointer)
}

/// `Il2CppSystem.Outer+Inner` → `Outer.Inner`
pub fn short_name(full_name: &str) -> String {
    let own = match full_name.split_once('+') {
        Some((outer, inner)) => format!("{}+{inner}", last_part(outer)),
        None => last_part(full_name).to_owned(),
    };
    own.split('+')
        .map(|part| part.split_once('`').map_or(part, |(name, _)| name))
        .collect::<Vec<_>>()
        .join(".")
}

fn last_part(name: &str) -> &str {
    name.rsplit_once('.').map_or(name, |(_, last)| last)
}

/// `List_1<int>`, `ref Vector3`
pub fn display(ty: &Ty) -> String {
    match ty {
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
        Type::TypedReference => "TypedReference".into(),
        Type::Class(name) | Type::Value(name) => short_name(&name.name),
        Type::Generic {
            name, arguments, ..
        } if &*name.name == "System.Nullable`1" => {
            format!("{}?", display_all(arguments))
        }
        Type::Generic {
            name, arguments, ..
        } => format!("{}<{}>", short_name(&name.name), display_all(arguments)),
        Type::Array(element) => format!("{}[]", display(element)),
        Type::MultiArray { element, rank, .. } => {
            format!(
                "{}[{}]",
                display(element),
                ",".repeat((*rank as usize).clamp(1, 32) - 1)
            )
        }
        Type::Pointer(target) => format!("{}*", display(target)),
        Type::ByRef(target) => format!("ref {}", display(target)),
        Type::TypeParam(index) => format!("T{index}"),
        Type::MethodParam(index) => format!("TMethod{index}"),
        Type::FunctionPointer(_) => "delegate*".into(),
        Type::Modified { ty, .. } | Type::Pinned(ty) => display(ty),
    }
}

pub fn display_all<'a>(types: impl IntoIterator<Item = &'a Ty>) -> String {
    types
        .into_iter()
        .map(display)
        .collect::<Vec<_>>()
        .join(", ")
}

/// `int GetScore(bool)`, with `static` in front where it applies.
pub fn display_method(name: &str, signature: &Sig) -> String {
    let start = if signature.has_this { "" } else { "static " };
    let params = display_all(&signature.params);
    if name == ".ctor" {
        return format!("constructor({params})");
    }
    format!("{start}{} {name}({params})", display(&signature.ret))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn class(name: &str) -> Ty {
        Type::Class(TypeName::new("A", name))
    }

    #[test]
    fn types_look_like_csharp() {
        let list = |argument| Type::Generic {
            value_type: false,
            name: TypeName::new("StageTour", "Il2CppSystem.Collections.Generic.List_1"),
            arguments: vec![argument],
        };
        assert_eq!(display(&list(Type::I32)), "List_1<int>");
        assert_eq!(
            display(&Type::by_ref(class("A.B.Outer`1+Inner"))),
            "ref Outer.Inner"
        );
        assert_eq!(display(&class("Global")), "Global");
        let method = MethodSig::new(false, Type::Void, vec![Type::String, Type::array(Type::U8)]);
        assert_eq!(
            display_method("Load", &method),
            "static void Load(string, byte[])"
        );
    }

    #[test]
    fn substitution_reaches_nested_places() {
        let ty = Type::array(Type::by_ref(Type::TypeParam(1)));
        assert_eq!(
            substitute(&ty, &[Type::I32, class("X")]),
            Type::array(Type::by_ref(class("X")))
        );
        assert_eq!(
            substitute(&Type::TypeParam(3), &[Type::I32]),
            Type::TypeParam(3)
        );
        // What is put in is not looked at again, or `T` standing for `T[]` would never end.
        assert_eq!(
            substitute(&Type::TypeParam(0), &[Type::array(Type::TypeParam(0))]),
            Type::array(Type::TypeParam(0))
        );
    }
}
