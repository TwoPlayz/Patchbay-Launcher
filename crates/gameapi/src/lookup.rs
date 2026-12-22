//! Finding things by name, and turning them back into readable text.

use crate::{GameApi, MethodDef, SigId, TypeDef, TypeId, TypeSig};
use std::collections::HashMap;

/// Full metadata name such as ``Some.Namespace.Outer`1+Inner``.
pub type TypeName = String;

/// Name tables for one index. Building them takes a moment, so keep the value around.
pub struct Lookup<'a> {
    pub api: &'a GameApi,
    by_name: HashMap<TypeName, Vec<TypeId>>,
}

impl<'a> Lookup<'a> {
    pub fn new(api: &'a GameApi) -> Self {
        let mut by_name: HashMap<TypeName, Vec<TypeId>> = HashMap::with_capacity(api.types.len());
        for id in 0..api.types.len() as TypeId {
            by_name.entry(api.full_name(id)).or_default().push(id);
        }
        Self { api, by_name }
    }

    /// Every type with this full name. More than one only if several assemblies define it.
    pub fn types(&self, full_name: &str) -> &[TypeId] {
        self.by_name.get(full_name).map_or(&[], Vec::as_slice)
    }

    /// The type with this full name in this assembly (name without `.dll`).
    pub fn type_in(&self, assembly: &str, full_name: &str) -> Option<TypeId> {
        self.types(full_name)
            .iter()
            .copied()
            .find(|&id| self.api.assembly_name(id) == assembly)
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.by_name.keys().map(String::as_str)
    }
}

impl GameApi {
    pub fn text(&self, id: u32) -> &str {
        &self.strings[id as usize]
    }

    pub fn ty(&self, id: TypeId) -> &TypeDef {
        &self.types[id as usize]
    }

    pub fn sig(&self, id: SigId) -> &TypeSig {
        &self.signatures[id as usize]
    }

    pub fn assembly_name(&self, id: TypeId) -> &str {
        self.text(self.assemblies[self.ty(id).assembly as usize].name)
    }

    pub fn full_name(&self, id: TypeId) -> TypeName {
        let def = self.ty(id);
        let name = self.text(def.name);
        match def.declaring {
            Some(outer) => format!("{}+{name}", self.full_name(outer)),
            None if self.text(def.namespace).is_empty() => name.to_owned(),
            None => format!("{}.{name}", self.text(def.namespace)),
        }
    }

    /// C#-like text for messages: `List<int>`, `ref Vector3`. `owner` and `method` give the generic
    /// parameters their names.
    pub fn display_sig(
        &self,
        id: SigId,
        owner: Option<TypeId>,
        method: Option<&MethodDef>,
    ) -> String {
        let inner = |id: SigId| self.display_sig(id, owner, method);
        match self.sig(id) {
            TypeSig::Void => "void".into(),
            TypeSig::Bool => "bool".into(),
            TypeSig::Char => "char".into(),
            TypeSig::I8 => "sbyte".into(),
            TypeSig::U8 => "byte".into(),
            TypeSig::I16 => "short".into(),
            TypeSig::U16 => "ushort".into(),
            TypeSig::I32 => "int".into(),
            TypeSig::U32 => "uint".into(),
            TypeSig::I64 => "long".into(),
            TypeSig::U64 => "ulong".into(),
            TypeSig::F32 => "float".into(),
            TypeSig::F64 => "double".into(),
            TypeSig::IntPtr => "nint".into(),
            TypeSig::UIntPtr => "nuint".into(),
            TypeSig::String => "string".into(),
            TypeSig::Object => "object".into(),
            TypeSig::TypedReference => "TypedReference".into(),
            TypeSig::Named(id) => self.short_name(*id, &[]),
            TypeSig::Generic(id, arguments) => {
                let arguments: Vec<_> = arguments.iter().map(|&id| inner(id)).collect();
                self.short_name(*id, &arguments)
            }
            TypeSig::Array(id) => format!("{}[]", inner(*id)),
            TypeSig::MultiArray(id, rank) => {
                format!(
                    "{}[{}]",
                    inner(*id),
                    ",".repeat(usize::from(*rank).saturating_sub(1))
                )
            }
            TypeSig::Pointer(id) => format!("{}*", inner(*id)),
            TypeSig::ByRef(id) => format!("ref {}", inner(*id)),
            TypeSig::TypeParam(index) => owner
                .and_then(|owner| self.ty(owner).generics.get(usize::from(*index)))
                .map_or_else(|| format!("!{index}"), |&name| self.text(name).to_owned()),
            TypeSig::MethodParam(index) => method
                .and_then(|method| method.generics.get(usize::from(*index)))
                .map_or_else(|| format!("!!{index}"), |&name| self.text(name).to_owned()),
            TypeSig::FunctionPointer => "delegate*".into(),
        }
    }

    /// `ReturnType Name(Type name, ...)`
    pub fn display_method(&self, owner: TypeId, method: &MethodDef) -> String {
        let params: Vec<_> = method
            .params
            .iter()
            .map(|param| {
                let ty = self.display_sig(param.ty, Some(owner), Some(method));
                let ty = match ty.strip_prefix("ref ") {
                    Some(rest) if param.flags & crate::flags::PARAM_OUT != 0 => {
                        format!("out {rest}")
                    }
                    Some(rest) if param.flags & crate::flags::PARAM_IN != 0 => format!("in {rest}"),
                    _ => ty,
                };
                format!("{ty} {}", self.text(param.name))
            })
            .collect();
        let ret = self.display_sig(method.ret, Some(owner), Some(method));
        format!("{ret} {}({})", self.text(method.name), params.join(", "))
    }

    /// `Outer<int>.Inner` without the namespace.
    fn short_name(&self, id: TypeId, arguments: &[String]) -> String {
        let def = self.ty(id);
        let (own, outer) = match def.declaring {
            Some(outer) => {
                let inherited = self.ty(outer).generics.len().min(arguments.len());
                (
                    &arguments[inherited..],
                    self.short_name(outer, &arguments[..inherited]) + ".",
                )
            }
            None => (arguments, String::new()),
        };
        let name = self.text(def.name);
        let name = name.split_once('`').map_or(name, |(name, _)| name);
        if own.is_empty() {
            format!("{outer}{name}")
        } else {
            format!("{outer}{name}<{}>", own.join(", "))
        }
    }
}
