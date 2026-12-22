//! Which C# type stands for which game type.

use crate::Reason;
use crate::interop::Interop;
use crate::names::is_left_out;
use patchbay_clr::{Token, Type};
use patchbay_gameapi::{GameApi, SigId, TypeId, TypeKind, TypeSig};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// Not generated; objects of it appear as `Il2CppObject`.
    LeftOutObject,
    /// Not generated. Its values have a size of their own, so no object can stand in for them.
    LeftOutValue,
    Enum,
    /// A C# struct with the same bytes.
    Struct,
    /// A C# class: everything else, structs with references included.
    Class,
}

impl Shape {
    pub fn is_left_out(self) -> bool {
        matches!(self, Self::LeftOutObject | Self::LeftOutValue)
    }
}

pub struct TypeMap<'a> {
    api: &'a GameApi,
    shapes: Vec<Shape>,
    tokens: Vec<Option<Token>>,
    nullable: Option<TypeId>,
    enumeration: Option<TypeId>,
    known: Known,
}

/// The types of `Patchbay.dll` and .NET that take part in the mapping.
pub struct Known {
    pub object: Type,
    pub structure: Type,
    pub delegate: Type,
    pub array: Token,
    pub nullable: Token,
}

impl<'a> TypeMap<'a> {
    pub fn new(api: &'a GameApi, interop: &Interop) -> Self {
        let system = |name: &str| {
            (0..api.types.len() as TypeId).find(|&id| {
                let def = api.ty(id);
                def.declaring.is_none()
                    && api.text(def.name) == name
                    && api.text(def.namespace) == "System"
            })
        };
        Self {
            api,
            shapes: shapes(api),
            tokens: vec![None; api.types.len()],
            nullable: system("Nullable`1"),
            enumeration: system("Enum"),
            known: interop.known(),
        }
    }

    pub fn shape(&self, id: TypeId) -> Shape {
        self.shapes[id as usize]
    }

    pub fn token(&self, id: TypeId) -> Option<Token> {
        self.tokens[id as usize]
    }

    pub fn set_token(&mut self, id: TypeId, token: Token) {
        self.tokens[id as usize] = Some(token);
    }

    /// The type itself, as its own members see it: `List<T>` for `List`.
    pub fn itself(&self, id: TypeId) -> Type {
        let arguments = (0..self.api.ty(id).generics.len() as u32)
            .map(Type::TypeParam)
            .collect();
        self.instance(id, arguments)
    }

    fn instance(&self, id: TypeId, arguments: Vec<Type>) -> Type {
        let Some(name) = self.token(id) else {
            return self.known.object.clone();
        };
        let value_type = self.shape(id) != Shape::Class;
        match (arguments.is_empty(), value_type) {
            (false, _) => Type::Generic {
                value_type,
                name,
                arguments,
            },
            (true, true) => Type::Value(name),
            (true, false) => Type::Class(name),
        }
    }

    /// Type of a variable or result.
    pub fn value(&self, sig: SigId) -> Result<Type, Reason> {
        Ok(match self.api.sig(sig) {
            TypeSig::Void => Type::Void,
            TypeSig::Bool => Type::Bool,
            TypeSig::Char => Type::Char,
            TypeSig::I8 => Type::I8,
            TypeSig::U8 => Type::U8,
            TypeSig::I16 => Type::I16,
            TypeSig::U16 => Type::U16,
            TypeSig::I32 => Type::I32,
            TypeSig::U32 => Type::U32,
            TypeSig::I64 => Type::I64,
            TypeSig::U64 => Type::U64,
            TypeSig::F32 => Type::F32,
            TypeSig::F64 => Type::F64,
            TypeSig::IntPtr | TypeSig::Pointer(_) | TypeSig::FunctionPointer => Type::IntPtr,
            TypeSig::UIntPtr => Type::UIntPtr,
            TypeSig::String => Type::String,
            TypeSig::Object | TypeSig::MultiArray(..) => self.known.object.clone(),
            TypeSig::TypedReference => return Err(Reason::TypedReference),
            TypeSig::ByRef(_) => return Err(Reason::HoldsReference),
            TypeSig::TypeParam(index) => Type::TypeParam((*index).into()),
            TypeSig::MethodParam(index) => Type::MethodParam((*index).into()),
            TypeSig::Array(element) => Type::Generic {
                value_type: false,
                name: self.known.array,
                arguments: vec![self.value(*element)?],
            },
            TypeSig::Named(id) => self.named(*id, &[])?,
            TypeSig::Generic(id, arguments) => self.named(*id, arguments)?,
        })
    }

    /// Type of a parameter, which can be `ref`.
    pub fn parameter(&self, sig: SigId) -> Result<Type, Reason> {
        match self.api.sig(sig) {
            TypeSig::ByRef(target) => Ok(Type::by_ref(self.value(*target)?)),
            _ => self.value(sig),
        }
    }

    /// Type of a result. C# can only follow a reference to a value that has the same bytes there.
    pub fn result(&self, sig: SigId) -> Result<Type, Reason> {
        match self.api.sig(sig) {
            TypeSig::ByRef(target) => match self.value(*target)? {
                target if is_plain(&target) => Ok(Type::by_ref(target)),
                _ => Err(Reason::ReturnsReference),
            },
            _ => self.value(sig),
        }
    }

    fn named(&self, id: TypeId, arguments: &[SigId]) -> Result<Type, Reason> {
        if arguments.len() != self.api.ty(id).generics.len() {
            return Err(Reason::OpenGeneric);
        }
        // Every enum fits into a variable of this type, which only an object can hold.
        if self.enumeration == Some(id) {
            return Ok(self.known.object.clone());
        }
        let arguments = arguments
            .iter()
            .map(|&sig| self.value(sig))
            .collect::<Result<Vec<_>, _>>()?;
        if self.nullable == Some(id) && arguments.iter().all(is_plain) {
            return Ok(Type::Generic {
                value_type: true,
                name: self.known.nullable,
                arguments,
            });
        }
        match self.shape(id) {
            Shape::LeftOutValue => Err(Reason::LeftOutValue),
            _ => Ok(self.instance(id, arguments)),
        }
    }

    pub fn base(&self, id: TypeId) -> Type {
        match self.api.ty(id).kind {
            TypeKind::Delegate => return self.known.delegate.clone(),
            TypeKind::Struct => return self.known.structure.clone(),
            _ => {}
        }
        let mut parent = self.api.ty(id).parent;
        while let Some(sig) = parent {
            match self.api.sig(sig) {
                // What a left-out class adds is lost, but not what the class above it has.
                TypeSig::Named(id) if self.shape(*id).is_left_out() => {
                    parent = self.api.ty(*id).parent
                }
                _ => {
                    return self
                        .value(sig)
                        .unwrap_or_else(|_| self.known.object.clone());
                }
            }
        }
        self.known.object.clone()
    }

    /// The number type an enum is based on.
    pub fn enum_value(&self, id: TypeId) -> Type {
        let value = self
            .api
            .ty(id)
            .fields
            .iter()
            .find(|field| !field.is_static());
        value
            .and_then(|field| self.value(field.ty).ok())
            .unwrap_or(Type::I32)
    }

    /// The primitive type of a constant: that of the enum for enum constants.
    pub fn constant_type(&self, sig: SigId) -> Option<Type> {
        match self.api.sig(sig) {
            TypeSig::Named(id) | TypeSig::Generic(id, _) if self.shape(*id) == Shape::Enum => {
                Some(self.enum_value(*id))
            }
            _ => self.value(sig).ok(),
        }
    }
}

/// Whether C# stores this type as a value without references.
fn is_plain(ty: &Type) -> bool {
    match ty {
        Type::Value(_)
        | Type::Generic {
            value_type: true, ..
        } => true,
        Type::Class(_)
        | Type::Generic { .. }
        | Type::String
        | Type::TypeParam(_)
        | Type::MethodParam(_) => false,
        _ => true,
    }
}

/// A type from inside a generic type, seen from outside with these arguments.
pub fn substitute(ty: &Type, arguments: &[Type]) -> Type {
    match ty {
        Type::TypeParam(index) => arguments.get(*index as usize).unwrap_or(ty).clone(),
        Type::ByRef(target) => Type::by_ref(substitute(target, arguments)),
        Type::Generic {
            value_type,
            name,
            arguments: inner,
        } => Type::Generic {
            value_type: *value_type,
            name: *name,
            arguments: inner.iter().map(|ty| substitute(ty, arguments)).collect(),
        },
        _ => ty.clone(),
    }
}

fn shapes(api: &GameApi) -> Vec<Shape> {
    let mut shapes = vec![None; api.types.len()];
    for id in 0..api.types.len() as TypeId {
        find_shape(api, id, &mut shapes);
    }
    shapes
        .into_iter()
        .map(|shape| shape.expect("the loop visits every type"))
        .collect()
}

fn find_shape(api: &GameApi, id: TypeId, shapes: &mut [Option<Shape>]) -> Shape {
    if let Some(known) = shapes[id as usize] {
        return known;
    }
    let def = api.ty(id);
    let is_value = matches!(def.kind, TypeKind::Struct | TypeKind::Enum);
    let shape = if is_left_out(api, id) {
        if is_value {
            Shape::LeftOutValue
        } else {
            Shape::LeftOutObject
        }
    } else if def.kind == TypeKind::Enum {
        Shape::Enum
    } else if def.kind == TypeKind::Struct && def.generics.is_empty() {
        // The answer for a struct that contains itself, which only a damaged index has.
        shapes[id as usize] = Some(Shape::Class);
        let mut fields = def.fields.iter().filter(|field| !field.is_static());
        let same_bytes = fields.all(|field| {
            u32::try_from(field.offset).is_ok_and(|offset| offset < def.size)
                && has_same_bytes(api, field.ty, shapes)
        });
        if same_bytes {
            Shape::Struct
        } else {
            Shape::Class
        }
    } else {
        Shape::Class
    };
    shapes[id as usize] = Some(shape);
    shape
}

/// Whether a field of this type can be a field of a C# struct.
fn has_same_bytes(api: &GameApi, sig: SigId, shapes: &mut [Option<Shape>]) -> bool {
    match api.sig(sig) {
        TypeSig::Named(id) => matches!(find_shape(api, *id, shapes), Shape::Enum | Shape::Struct),
        TypeSig::Generic(id, _) => find_shape(api, *id, shapes) == Shape::Enum,
        TypeSig::Void
        | TypeSig::String
        | TypeSig::Object
        | TypeSig::TypedReference
        | TypeSig::Array(_)
        | TypeSig::MultiArray(..)
        | TypeSig::ByRef(_)
        | TypeSig::TypeParam(_)
        | TypeSig::MethodParam(_) => false,
        TypeSig::Bool
        | TypeSig::Char
        | TypeSig::I8
        | TypeSig::U8
        | TypeSig::I16
        | TypeSig::U16
        | TypeSig::I32
        | TypeSig::U32
        | TypeSig::I64
        | TypeSig::U64
        | TypeSig::F32
        | TypeSig::F64
        | TypeSig::IntPtr
        | TypeSig::UIntPtr
        | TypeSig::Pointer(_)
        | TypeSig::FunctionPointer => true,
    }
}
