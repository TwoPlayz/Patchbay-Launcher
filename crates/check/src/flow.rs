//! Does the code of a method keep to what C# allows without `unsafe`?
//!
//! .NET does not check this itself: a DLL that was not made by the C# compiler can treat a number as
//! an address, or one class as another, and then do whatever native code can. So the code is followed
//! along every path with the types of all values on the stack. A few things that look dangerous are
//! what the compiler makes from `stackalloc`, constant data and inline arrays; they are recognised by
//! proving that the size is right, not by their looks.
//!
//! Everything else in the sandbox relies on this: with raw memory a mod could get around all other rules.

use crate::dotnet::{self, Kind as DotnetKind};
use crate::types::{Sig, Ty, primitive, substitute, substitute_all};
use crate::world::{Resolved, World};
use patchbay_clr::{
    Assembly, Body, ClauseKind, Constant, Error, Instruction, Member, MemberSig, Method, Opcode,
    Operand, Table, Token, Type, TypeDef, TypeName, Value,
};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

/// Instructions followed in one method. Ends the work on code made to take forever.
const MAX_STEPS: usize = 8_000_000;
/// Different classes one value can have after branches.
const MAX_CLASSES: usize = 16;
const MAX_DEPTH: u32 = 12;
/// Fields looked at to judge one struct.
const MAX_FIELDS: u32 = 2_000;
/// Stands for "somewhere in the memory of this method" where the variable is not known.
const SOMEWHERE: usize = usize::MAX;
/// The class in which the compiler keeps its own methods and data.
const HELPERS: &str = "<PrivateImplementationDetails>";
const HAS_DATA: u16 = 0x100;
const LAYOUT: u32 = 0x18;
const EXPLICIT_LAYOUT: u32 = 0x10;
const INTERFACE: u32 = 0x20;
const SEALED: u32 = 0x100;
/// ECMA-335 `GenericParamAttributes.ReferenceTypeConstraint`.
const ONLY_CLASSES: u16 = 0x4;
const OUT: u16 = 0x2;

/// Where and why code is not safe.
pub struct Problem {
    pub offset: u32,
    pub reason: String,
}

type Step<T = ()> = Result<T, String>;

/// A type, always written the same way: see [`Flow::normal`].
#[derive(Debug, Clone, PartialEq)]
struct Known {
    ty: Ty,
    /// Whether it is a struct. Not known for type parameters.
    is_value: Option<bool>,
    /// A struct inside an object.
    is_boxed: bool,
}

/// How much is known about a number.
#[derive(Debug, Clone, PartialEq)]
enum Number {
    Any,
    Constant(i64),
    /// What a variable had after the store with this position.
    Variable(usize),
    /// Counts from 0 and is smaller than this.
    Below(i64),
    SizeOf(Ty),
    /// Made with overflow check.
    Product(Box<Self>, Box<Self>),
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    /// Of any size, addresses included.
    Number(Number),
    Fraction,
    Null,
    /// An object or struct. Several types only for objects, after branches.
    Object {
        types: Vec<Known>,
        /// It points into the memory of this method.
        is_local: bool,
        /// The argument it was just loaded from.
        argument: Option<usize>,
    },
    /// `ref`, with the variable of this method it points to.
    Ref {
        to: Known,
        variable: Option<usize>,
        /// Into an array that may really be one of a derived class. Reading is fine.
        is_read_only: bool,
    },
    /// From `stackalloc`.
    Memory {
        size: Number,
        offset: i64,
    },
    /// Constant data in the DLL.
    Data {
        size: u32,
    },
    Function(Rc<Target>),
}

/// A method or field with the types it has where it is used.
#[derive(Debug, PartialEq)]
struct Target {
    /// It is one of the methods for inline arrays.
    helper: Option<Helper>,
    declaring: Known,
    name: String,
    has_this: bool,
    /// A method of a struct that says it returns a `ref` into the struct itself.
    is_unscoped: bool,
    params: Vec<Known>,
    /// Of each parameter: the method does not keep a `ref` it gets. `None` if its code is not known.
    is_scoped: Option<Vec<bool>>,
    /// Of a field: its type.
    ret: Known,
    arguments: Vec<Ty>,
}

/// Position in the code: stack and what is known about numbers in variables.
#[derive(Debug, Clone, PartialEq, Default)]
struct State {
    stack: Vec<Kind>,
    numbers: BTreeMap<usize, Number>,
}

/// Methods the compiler adds for inline arrays. They need tricks inside, but are fine if called with a
/// type and size that fit.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Helper {
    Span,
    Element,
    First,
}

pub struct Flow<'w, 'a> {
    world: &'w World<'a>,
    assembly: &'a Assembly,
    helpers: HashMap<Token, Helper>,
    targets: RefCell<HashMap<Token, Rc<Target>>>,
    /// Of calls to `is_assignable` inside each other.
    depth: Cell<u32>,
}

impl<'w, 'a> Flow<'w, 'a> {
    pub fn new(world: &'w World<'a>, assembly: &'a Assembly) -> Self {
        let mut flow = Self {
            world,
            assembly,
            helpers: HashMap::new(),
            targets: RefCell::default(),
            depth: Cell::new(0),
        };
        flow.helpers = assembly
            .methods()
            .filter(|method| method.is_static() && method.declaring_type().full_name() == HELPERS)
            .filter(|method| assembly.generic_params(method.token()).count() == 2)
            .filter_map(|method| Some((method.token(), flow.helper(&method)?)))
            .collect();
        flow
    }

    /// Whether a method only wraps the compiler's access to inline arrays.
    pub fn is_helper(&self, method: Token) -> bool {
        self.helpers.contains_key(&method)
    }

    /// The first unsafe thing on some path through a method.
    pub fn check(&self, method: &Method<'a>) -> Result<Option<Problem>, Error> {
        if self.is_helper(method.token()) {
            return Ok(None);
        }
        let Some(body) = method.body()? else {
            return Ok(None);
        };
        let mut walk = self.walk(method, &body)?;
        let result = walk.run();
        Ok(result.err().map(|reason| Problem {
            offset: walk.offset,
            reason,
        }))
    }

    /// Offsets at which a method writes to its arguments, by their number. `this` counts as one. Some
    /// structs of the game are classes in C#, and changing such an object counts as well.
    pub fn written_arguments(
        &self,
        method: &Method<'a>,
    ) -> Result<BTreeMap<usize, BTreeSet<u32>>, Error> {
        let Some(body) = method.body()? else {
            return Ok(BTreeMap::new());
        };
        let mut walk = self.walk(method, &body)?;
        // Code that is not safe is reported on its own. What was found before that is still true.
        let _ = walk.run();
        Ok(walk.written)
    }

    fn walk<'f>(
        &'f self,
        method: &'f Method<'a>,
        body: &'f Body,
    ) -> Result<Walk<'f, 'w, 'a>, Error> {
        let signature = self.assembly.name_method(&method.signature()?);
        let mut variables = Vec::new();
        if signature.has_this {
            let own = self.own_type(&method.declaring_type());
            let is_value = own.is_value == Some(true);
            variables.push(if is_value {
                Known {
                    ty: Type::by_ref(own.ty),
                    is_value: None,
                    is_boxed: false,
                }
            } else {
                own
            });
        }
        variables.extend(signature.params.iter().map(|ty| self.known(ty)));
        let locals_start = variables.len();
        variables.extend(
            body.locals
                .iter()
                .map(|ty| self.known(&self.assembly.name_type(ty))),
        );

        // `this` is a `ref` in every struct.
        let own = method.declaring_type().is_value_type() && !is_unscoped(method);
        let mut is_scoped = if signature.has_this {
            vec![own]
        } else {
            Vec::new()
        };
        is_scoped.extend(scoped_params(method, signature.params.len()));
        let is_ref = |variable: usize| matches!(variables[variable].ty, Type::ByRef(_));
        let mut is_local = vec![false; variables.len()];
        for (variable, _) in is_scoped
            .iter()
            .enumerate()
            .filter(|(_, is_scoped)| **is_scoped)
        {
            is_local[variable] = !is_ref(variable);
        }

        Ok(Walk {
            flow: self,
            method,
            body,
            is_shared: vec![false; variables.len()],
            is_local,
            variables,
            locals_start,
            ret: self.known(&signature.ret),
            is_scoped,
            targets: HashSet::new(),
            counters: HashMap::new(),
            written: BTreeMap::new(),
            offset: 0,
            steps: 0,
            is_changed: false,
        })
    }

    /// A class whose objects lie on top of each other can turn one type into another. .NET itself only
    /// refuses to mix objects with numbers.
    pub fn has_overlapping_fields(&self, ty: &TypeDef) -> bool {
        if ty.flags() & LAYOUT != EXPLICIT_LAYOUT {
            return false;
        }
        let mut ranges = Vec::new();
        for field in ty.fields().filter(|field| !field.is_static()) {
            let Ok(signature) = field.signature() else {
                return true;
            };
            let known = self.known(&self.assembly.name_type(&signature));
            let start = field.offset().unwrap_or(0);
            let size = match self.size(&known.ty) {
                Some(size) => size as u32,
                None if known.is_value == Some(false) => 8,
                // How large another struct is does not matter much: nobody puts something behind it by hand.
                None => u32::MAX,
            };
            ranges.push((
                start,
                start.saturating_add(size),
                self.is_open(&known.ty, true, &mut { MAX_FIELDS }),
            ));
        }
        ranges.sort_unstable();
        ranges.iter().enumerate().any(|(index, (_, end, is_open))| {
            ranges[index + 1..]
                .iter()
                .any(|(start, _, other)| start < end && !(*is_open && *other))
        })
    }

    /// Whether any content is a valid one: numbers, and structs made of them. A struct that holds an
    /// address relies on where it came from.
    fn is_open(&self, ty: &Ty, is_visible: bool, left: &mut u32) -> bool {
        // Every struct contains fewer than the one around it, except in a crafted DLL.
        let Some(rest) = left.checked_sub(1) else {
            return false;
        };
        *left = rest;
        if self.size(ty).is_some() {
            return is_visible
                || !matches!(
                    ty,
                    Type::IntPtr | Type::UIntPtr | Type::Pointer(_) | Type::FunctionPointer(_)
                );
        }
        let Some(name) = ty.name() else { return false };
        match self.world.resolve(name) {
            Resolved::Defined(origin, definition) if definition.is_value_type() => {
                let Some(assembly) = origin.assembly() else {
                    return false;
                };
                definition
                    .fields()
                    .filter(|field| !field.is_static())
                    .all(|field| {
                        field.signature().is_ok_and(|ty| {
                            self.is_open(&self.normal(&assembly.name_type(&ty)), false, left)
                        })
                    })
            }
            Resolved::Framework => {
                name.name.starts_with("System.Numerics.")
                    || [
                        "System.Guid",
                        "System.Half",
                        "System.TimeSpan",
                        "System.Int128",
                        "System.UInt128",
                    ]
                    .contains(&&*name.name)
            }
            _ => false,
        }
    }

    // ---- types ----

    /// Without modifiers, with one name for everything in .NET, and classes looking like structs.
    fn normal(&self, ty: &Ty) -> Ty {
        let boxed = |ty: &Ty| Box::new(self.normal(ty));
        match ty {
            Type::Modified { ty, .. } | Type::Pinned(ty) => self.normal(ty),
            Type::Class(name) | Type::Value(name) => {
                let name = self.normal_name(name);
                primitive(&name.name)
                    .filter(|_| name.assembly.is_empty())
                    .unwrap_or(Type::Class(name))
            }
            Type::Generic {
                name, arguments, ..
            } => Type::Generic {
                value_type: false,
                name: self.normal_name(name),
                arguments: arguments.iter().map(|ty| self.normal(ty)).collect(),
            },
            Type::Array(element) => Type::Array(boxed(element)),
            Type::MultiArray { element, rank, .. } => Type::MultiArray {
                element: boxed(element),
                rank: *rank,
                sizes: vec![],
                lower_bounds: vec![],
            },
            Type::ByRef(target) => Type::ByRef(boxed(target)),
            Type::Pointer(target) => Type::Pointer(boxed(target)),
            other => other.clone(),
        }
    }

    fn normal_name(&self, name: &TypeName) -> TypeName {
        match self.world.resolve(name) {
            Resolved::Framework => TypeName::new("", &name.name),
            _ => TypeName::new(&name.assembly.to_ascii_lowercase(), &name.name),
        }
    }

    /// A type from a signature, which says what is a struct.
    fn known(&self, ty: &Ty) -> Known {
        let is_value = match ty.unmodified() {
            Type::Class(_)
            | Type::Generic {
                value_type: false, ..
            } => Some(false),
            Type::Value(_)
            | Type::Generic {
                value_type: true, ..
            } => Some(true),
            _ => None,
        };
        self.with_kind(ty, is_value)
    }

    fn with_kind(&self, ty: &Ty, is_value: Option<bool>) -> Known {
        let ty = self.normal(ty);
        let is_value = match &ty {
            Type::String | Type::Object | Type::Array(_) | Type::MultiArray { .. } => Some(false),
            Type::Class(name) | Type::Generic { name, .. } => match self.definition(name) {
                Some(ty) => Some(ty.is_value_type()),
                None => dotnet::find(&name.name)
                    .map(|kind| {
                        matches!(
                            kind,
                            DotnetKind::Struct | DotnetKind::RefStruct | DotnetKind::Enum(_)
                        )
                    })
                    .or(is_value),
            },
            Type::TypeParam(_) | Type::MethodParam(_) | Type::Void | Type::ByRef(_) => None,
            _ => Some(true),
        };
        Known {
            ty,
            is_value,
            is_boxed: false,
        }
    }

    /// The operand of `newarr`, `box` and so on. A reference to another assembly is only a name.
    fn known_token(&self, token: Token) -> Step<Known> {
        let ty = self
            .assembly
            .resolve_type(token)
            .map_err(|error: Error| error.to_string())?;
        Ok(match &ty {
            Type::Class(_) => self.with_kind(&ty, None),
            _ => self.known(&ty),
        })
    }

    fn definition(&self, name: &TypeName) -> Option<TypeDef<'a>> {
        self.world.definition(name)
    }

    fn own_type(&self, ty: &TypeDef) -> Known {
        let name = TypeName::new(self.assembly.name(), ty.full_name());
        let count = self.assembly.generic_params(ty.token()).count() as u32;
        let is_value = ty.is_value_type();
        self.known(&match count {
            0 if is_value => Type::Value(name),
            0 => Type::Class(name),
            _ => Type::Generic {
                value_type: is_value,
                name,
                arguments: (0..count).map(Type::TypeParam).collect(),
            },
        })
    }

    /// A struct of the game that is a class in C#, because it contains references. The object is a copy.
    pub fn is_struct_of_game(&self, ty: &Ty) -> bool {
        let bases = self.world.bases(ty);
        let mut bases = bases.iter().filter_map(Type::name);
        bases.any(|base| {
            self.world
                .is_patchbay(base, "Patchbay.Interop.Il2CppStruct")
        })
    }

    fn is_interface(&self, ty: &Ty) -> bool {
        let Some(name) = ty.name() else { return false };
        match self.definition(name) {
            Some(ty) => ty.flags() & INTERFACE != 0,
            None => dotnet::find(&name.name) == Some(DotnetKind::Interface),
        }
    }

    /// Bytes of an enum.
    fn enum_size(&self, ty: &Ty) -> Option<i64> {
        let name = ty.name()?;
        match self.definition(name) {
            Some(ty) => match self.normal(&ty.enum_type()?) {
                // Only in a crafted DLL, and there it can go round in circles.
                Type::Class(_) | Type::Generic { .. } => None,
                number => self.size(&number),
            },
            None => match dotnet::find(&name.name) {
                Some(DotnetKind::Enum(size)) => Some(size),
                _ => None,
            },
        }
    }

    /// Bytes of numbers and enums.
    fn size(&self, ty: &Ty) -> Option<i64> {
        Some(match ty {
            Type::Bool | Type::I8 | Type::U8 => 1,
            Type::Char | Type::I16 | Type::U16 => 2,
            Type::I32 | Type::U32 | Type::F32 => 4,
            Type::I64 | Type::U64 | Type::F64 | Type::IntPtr | Type::UIntPtr | Type::Pointer(_) => {
                8
            }
            Type::FunctionPointer(_) => 8,
            Type::Class(_) | Type::Generic { .. } => return self.enum_size(ty),
            _ => return None,
        })
    }

    /// Types that can hold a `ref`, and therefore must not outlive what it points to.
    fn is_ref_struct(&self, ty: &Ty) -> bool {
        let Some(name) = ty.name() else { return false };
        match self.definition(name) {
            Some(ty) => ty.attributes().any(|attribute| {
                attribute.type_name().is_ok_and(|name| {
                    &*name.name == "System.Runtime.CompilerServices.IsByRefLikeAttribute"
                })
            }),
            None => dotnet::find(&name.name) == Some(DotnetKind::RefStruct),
        }
    }

    /// Whether an object can be used as another type without a check at run time.
    fn is_assignable(&self, from: &Known, to: &Known, method: &Method) -> bool {
        // Constraints and delegates can refer to each other without end.
        if self.depth.get() >= MAX_DEPTH {
            return false;
        }
        self.depth.set(self.depth.get() + 1);
        let result = self.is_assignable_type(from, to, method);
        self.depth.set(self.depth.get() - 1);
        result
    }

    fn is_assignable_type(&self, from: &Known, to: &Known, method: &Method) -> bool {
        let is_class = self.is_class_param(&from.ty, method);
        if from.ty == to.ty {
            return !from.is_boxed || is_class;
        }
        // Boxing a class changes nothing.
        if from.is_boxed || is_class {
            let is_base = matches!(&to.ty, Type::Class(name) if matches!(&*name.name, "System.ValueType" | "System.Enum"));
            return to.ty == Type::Object
                || is_base
                || self.is_interface(&to.ty)
                || self
                    .constraints(&from.ty, method)
                    .iter()
                    .any(|limit| self.is_assignable(limit, to, method));
        }
        let is_param = |ty: &Ty| matches!(ty, Type::TypeParam(_) | Type::MethodParam(_));
        if from.is_value == Some(true)
            || to.is_value == Some(true)
            || is_param(&from.ty)
            || is_param(&to.ty)
        {
            return false;
        }
        if to.ty == Type::Object || self.is_interface(&to.ty) {
            return true;
        }
        if from.ty.name().is_some()
            && from.ty.name() == to.ty.name()
            && self.fits_as_delegate(&from.ty, &to.ty, method)
        {
            return true;
        }
        let Some(wanted) = to.ty.name() else {
            // Arrays of objects can be used as arrays of a class above.
            return match (&from.ty, &to.ty) {
                (Type::Array(from), Type::Array(to)) => {
                    let element = |ty: &Ty| self.with_kind(ty, None);
                    let (from, to) = (element(from), element(to));
                    from.is_value != Some(true) && self.is_assignable(&from, &to, method)
                }
                _ => false,
            };
        };
        if self.definition(wanted).is_some() {
            return self
                .world
                .bases(&from.ty)
                .iter()
                .any(|base| self.normal(base) == to.ty);
        }
        // From here on, the target is a class of .NET.
        match &from.ty {
            Type::Array(_) | Type::MultiArray { .. } => &*wanted.name == "System.Array",
            Type::Class(name) | Type::Generic { name, .. } if self.definition(name).is_some() => {
                let bases = self.world.bases(&from.ty);
                // The last one belongs to .NET.
                let base = self.normal(bases.last().unwrap_or(&from.ty));
                base != from.ty && self.is_assignable(&self.with_kind(&base, None), to, method)
            }
            // Only delegates and interfaces let their arguments vary.
            Type::Generic { name, .. } if name == wanted => false,
            Type::Class(name) | Type::Generic { name, .. } => {
                dotnet::bases(&name.name).any(|base| *base == *wanted.name)
            }
            _ => false,
        }
    }

    /// `Func<string>` can be used as `Func<object>`, and `Action<object>` as `Action<string>`.
    fn fits_as_delegate(&self, from: &Ty, to: &Ty, method: &Method) -> bool {
        let (Some((own, returned)), Some((given, wanted))) =
            (self.invoke_signature(from), self.invoke_signature(to))
        else {
            return false;
        };
        let is_same =
            |from: &Known, to: &Known| from.ty == to.ty || self.is_assignable(from, to, method);
        given.iter().zip(&own).all(|(from, to)| is_same(from, to)) && is_same(&returned, &wanted)
    }

    /// A type parameter for which only classes can be put in.
    fn is_class_param(&self, ty: &Ty, method: &Method) -> bool {
        let (owner, index) = match ty {
            Type::TypeParam(index) => (method.declaring_type().token(), *index),
            Type::MethodParam(index) => (method.token(), *index),
            _ => return false,
        };
        let mut params = self.assembly.generic_params(owner);
        let is_marked =
            params.any(|param| u32::from(param.index) == index && param.flags & ONLY_CLASSES != 0);
        is_marked
            || self.constraints(ty, method).iter().any(|limit| {
                limit.is_value == Some(false)
                    && !self.is_interface(&limit.ty)
                    && limit.ty != Type::Object
                    && !limit.ty.name().is_some_and(|name| {
                        matches!(&*name.name, "System.ValueType" | "System.Enum")
                    })
            })
    }

    fn constraints(&self, ty: &Ty, method: &Method) -> Vec<Known> {
        let (owner, index) = match ty {
            Type::TypeParam(index) => (method.declaring_type().token(), *index),
            Type::MethodParam(index) => (method.token(), *index),
            _ => return Vec::new(),
        };
        self.assembly
            .generic_params(owner)
            .filter(|param| u32::from(param.index) == index)
            .flat_map(|param| param.constraints)
            .filter_map(|token| self.known_token(token).ok())
            .collect()
    }

    // ---- members ----

    fn target(&self, token: Token) -> Step<Rc<Target>> {
        if let Some(known) = self.targets.borrow().get(&token) {
            return Ok(known.clone());
        }
        let member = self
            .assembly
            .resolve_member(token)
            .map_err(|error: Error| error.to_string())?;
        let target = Rc::new(self.make_target(&member)?);
        self.targets.borrow_mut().insert(token, target.clone());
        Ok(target)
    }

    fn make_target(&self, member: &Member) -> Step<Target> {
        let mut helper = None;
        if let Some(name) = member
            .declaring_name()
            .filter(|name| &*name.name == HELPERS)
        {
            // It was checked that the code in this DLL calls its helpers correctly, others are not for it.
            let ty = self
                .definition(name)
                .filter(|_| *name.assembly == *self.assembly.name());
            let ty = ty.ok_or("uses what the compiler made for another DLL")?;
            helper = ty
                .methods()
                .filter(|method| method.name() == member.name)
                .find_map(|method| self.helpers.get(&method.token()).copied());
        }
        let outer = match member.declaring.unmodified() {
            Type::Generic { arguments, .. } => arguments.as_slice(),
            _ => &[],
        };
        let known = |ty: &Ty| self.known(&substitute_all(ty, outer, &member.generic_arguments));
        let declaring = match &member.declaring {
            ty @ Type::Class(_) => self.with_kind(ty, None),
            ty => self.known(ty),
        };
        let (has_this, params, ret) = match &member.signature {
            MemberSig::Field(ty) => (false, Vec::new(), known(ty)),
            MemberSig::Method(method) => (
                method.has_this,
                method.params.iter().map(known).collect(),
                known(&method.ret),
            ),
        };
        let params: Vec<Known> = params;
        let definition = member
            .declaring_name()
            .and_then(|name| self.definition(name));
        // Overloads are not told apart: all of them have to be harmless.
        let methods = |ty: &TypeDef<'a>| ty.methods().filter(|method| method.name() == member.name);
        let is_unscoped =
            definition.is_some_and(|ty| methods(&ty).any(|method| is_unscoped(&method)));
        let is_scoped = definition.map(|ty| {
            let mut all = vec![true; params.len()];
            for method in methods(&ty) {
                all.iter_mut()
                    .zip(scoped_params(&method, params.len()))
                    .for_each(|(all, one)| *all &= one);
            }
            all
        });
        let arguments: Vec<Ty> = member
            .generic_arguments
            .iter()
            .map(|ty| self.normal(ty))
            .collect();
        // These make structs from any bytes, also structs of the game with an address in them.
        let is_reinterpreting = member.declaring_name().is_some_and(|name| {
            self.world
                .is_framework(name, "System.Runtime.InteropServices.MemoryMarshal")
                && matches!(
                    &*member.name,
                    "AsBytes" | "Cast" | "Read" | "TryRead" | "Write" | "TryWrite"
                )
        });
        if is_reinterpreting
            && !arguments
                .iter()
                .all(|ty| self.is_open(ty, true, &mut { MAX_FIELDS }))
        {
            return Err(format!(
                "uses `MemoryMarshal.{}` for something that is not made of numbers",
                member.name
            ));
        }
        Ok(Target {
            helper,
            declaring,
            name: member.name.clone(),
            has_this,
            is_unscoped,
            params,
            is_scoped,
            ret,
            arguments,
        })
    }

    /// Parameters and result of a delegate, where they are known.
    fn invoke_signature(&self, delegate: &Ty) -> Option<(Vec<Known>, Known)> {
        let name = delegate.name()?;
        let arguments = match delegate {
            Type::Generic { arguments, .. } => arguments.as_slice(),
            _ => &[],
        };
        if let Some(ty) = self.definition(name) {
            let base = self.assembly_of(name)?.resolve_type(ty.base()?).ok()?;
            if !base
                .name()
                .is_some_and(|name| self.world.is_framework(name, "System.MulticastDelegate"))
            {
                return None;
            }
            let invoke = ty.methods().find(|method| method.name() == "Invoke")?;
            let signature: Sig = self
                .assembly_of(name)?
                .name_method(&invoke.signature().ok()?);
            let known = |ty: &Ty| self.known(&substitute(ty, arguments));
            return Some((
                signature.params.iter().map(known).collect(),
                known(&signature.ret),
            ));
        }
        let (ret, params) = dotnet::delegate(&name.name)?;
        let known = |ty: &Ty| self.with_kind(&substitute(ty, arguments), None);
        Some((params.iter().map(known).collect(), known(&ret)))
    }

    fn assembly_of(&self, name: &TypeName) -> Option<&'a Assembly> {
        match self.world.resolve(name) {
            Resolved::Defined(origin, _) => origin.assembly(),
            _ => None,
        }
    }

    // ---- inline arrays ----

    fn helper(&self, method: &Method) -> Option<Helper> {
        const ARRAY: Ty = Type::MethodParam(0);
        const ELEMENT: Ty = Type::MethodParam(1);
        let body = method.body().ok()??;
        let mut code = Vec::new();
        for instruction in &body.instructions {
            code.push(match (instruction.opcode, &instruction.operand) {
                (Opcode::Ldarg0, _) => "array",
                (Opcode::Ldarg1, _) => "number",
                (Opcode::Ret, _) => "ret",
                (Opcode::Call, Operand::Token(token)) => {
                    let member = self.assembly.resolve_member(*token).ok()?;
                    let name = member.declaring_name()?;
                    let is = |ty: &str| self.world.is_framework(name, ty);
                    let is_unsafe = is("System.Runtime.CompilerServices.Unsafe");
                    let is_marshal = is("System.Runtime.InteropServices.MemoryMarshal");
                    match (&*member.name, &member.generic_arguments[..]) {
                        ("AsRef", [ARRAY]) if is_unsafe => "same",
                        ("As", [ARRAY, ELEMENT]) if is_unsafe => "as",
                        ("Add", [ELEMENT]) if is_unsafe => "add",
                        ("CreateSpan" | "CreateReadOnlySpan", [ELEMENT]) if is_marshal => "span",
                        _ => return None,
                    }
                }
                _ => return None,
            });
        }
        code.retain(|part| *part != "same");
        let signature = self.assembly.name_method(&method.signature().ok()?);
        let params: Vec<&Ty> = signature.params.iter().map(Type::unmodified).collect();
        let array = Type::by_ref(ARRAY);
        let element = *signature.ret.unmodified() == Type::by_ref(ELEMENT);
        match (code.as_slice(), &params[..]) {
            (["array", "as", "number", "span", "ret"], [first, Type::I32]) if **first == array => {
                Some(Helper::Span)
            }
            (["array", "as", "number", "add", "ret"], [first, Type::I32])
                if **first == array && element =>
            {
                Some(Helper::Element)
            }
            (["array", "as", "ret"], [first]) if **first == array && element => Some(Helper::First),
            _ => None,
        }
    }

    /// Element type and length of a struct with `[InlineArray]`.
    fn inline_array(&self, ty: &Ty) -> Option<(Ty, i64)> {
        let name = ty.name()?;
        let arguments = match ty {
            Type::Generic { arguments, .. } => arguments.as_slice(),
            _ => &[],
        };
        let Some(definition) = self.definition(name) else {
            let length = name
                .name
                .strip_prefix("System.Runtime.CompilerServices.InlineArray")?
                .strip_suffix("`1")?;
            return Some((arguments.first()?.clone(), length.parse().ok()?));
        };
        let assembly = self.assembly_of(name)?;
        let mut fields = definition.fields().filter(|field| !field.is_static());
        let (field, None) = (fields.next()?, fields.next()) else {
            return None;
        };
        let element = assembly.name_type(&field.signature().ok()?);
        let values = definition
            .attributes()
            .find(|attribute| {
                attribute.type_name().is_ok_and(|name| {
                    self.world.is_framework(
                        &name,
                        "System.Runtime.CompilerServices.InlineArrayAttribute",
                    )
                })
            })?
            .values()
            .ok()?;
        match values.positional[..] {
            [Value::Constant(Constant::I32(length))] => Some((
                self.normal(&substitute(&element, arguments)),
                i64::from(length),
            )),
            _ => None,
        }
    }
}

/// Parameters written as `out` or `scoped`.
fn scoped_params(method: &Method, count: usize) -> Vec<bool> {
    let mut is_scoped = vec![false; count];
    for param in method.params() {
        let Some(place) = usize::from(param.sequence())
            .checked_sub(1)
            .and_then(|at| is_scoped.get_mut(at))
        else {
            continue;
        };
        *place = param.flags() & OUT != 0
            || param.attributes().any(|attribute| {
                attribute.type_name().is_ok_and(|name| {
                    &*name.name == "System.Runtime.CompilerServices.ScopedRefAttribute"
                })
            });
    }
    is_scoped
}

/// `[UnscopedRef]`, on the method or its property.
fn is_unscoped(method: &Method) -> bool {
    let is_mark = |attribute: patchbay_clr::Attribute| {
        attribute
            .type_name()
            .is_ok_and(|name| &*name.name == "System.Diagnostics.CodeAnalysis.UnscopedRefAttribute")
    };
    method.attributes().any(is_mark)
        || method.declaring_type().properties().any(|property| {
            property
                .getter()
                .is_some_and(|getter| getter.token() == method.token())
                && property.attributes().any(is_mark)
        })
}

fn is_span(ty: &Ty) -> bool {
    matches!(ty, Type::Generic { name, .. }
        if name.assembly.is_empty() && matches!(&*name.name, "System.Span`1" | "System.ReadOnlySpan`1"))
}

fn plain(ty: Ty) -> Known {
    Known {
        ty,
        is_value: Some(true),
        is_boxed: false,
    }
}

const ANY: Kind = Kind::Number(Number::Any);

/// One method.
struct Walk<'f, 'w, 'a> {
    flow: &'f Flow<'w, 'a>,
    method: &'f Method<'a>,
    body: &'f Body,
    /// Arguments, then locals.
    variables: Vec<Known>,
    locals_start: usize,
    /// Its address is taken, so its value can change unseen.
    is_shared: Vec<bool>,
    /// It may point into the memory of this method. Once true, it stays: C# decides this for the whole
    /// life of a variable as well.
    is_local: Vec<bool>,
    is_changed: bool,
    ret: Known,
    /// Arguments that must not leave the method.
    is_scoped: Vec<bool>,
    /// Offsets where paths meet.
    targets: HashSet<u32>,
    /// Offsets at which a loop loads its counter, with the end it counts to.
    counters: HashMap<u32, i64>,
    /// Offsets at which arguments, or parts of them, get another value.
    written: BTreeMap<usize, BTreeSet<u32>>,
    /// Of the current instruction.
    offset: u32,
    steps: usize,
}

impl Walk<'_, '_, '_> {
    fn run(&mut self) -> Step {
        for instruction in &self.body.instructions {
            match &instruction.operand {
                Operand::Target(target) => drop(self.targets.insert(*target)),
                Operand::Switch(targets) => self.targets.extend(targets),
                _ => {}
            }
            if matches!(
                instruction.opcode,
                Opcode::LdlocaS | Opcode::Ldloca | Opcode::LdargaS | Opcode::Ldarga
            ) {
                let index = self.variable(instruction)?;
                self.is_shared[index] = true;
            }
        }
        for clause in &self.body.clauses {
            self.targets.insert(clause.handler_start);
            if let ClauseKind::Filter { start } = clause.kind {
                self.targets.insert(start);
            }
        }
        self.counters = self.find_counters();
        // Another round if a variable turned out to be local only after it was used.
        loop {
            self.is_changed = false;
            self.round()?;
            if !self.is_changed {
                return Ok(());
            }
        }
    }

    fn round(&mut self) -> Step {
        // Numbers of arguments count from the far end, those of stores from the start.
        let numbers = (0..self.locals_start)
            .filter(|variable| self.is_tracked(*variable))
            .map(|variable| (variable, Number::Variable(SOMEWHERE - variable)))
            .collect();
        let mut open = vec![(
            0,
            State {
                stack: Vec::new(),
                numbers,
            },
        )];
        for clause in &self.body.clauses {
            let caught = |ty: Known| State {
                stack: vec![object(ty)],
                ..State::default()
            };
            let object = || caught(self.flow.with_kind(&Type::Object, None));
            open.push((
                clause.handler_start,
                match clause.kind {
                    ClauseKind::Catch(ty) => caught(self.flow.known_token(ty)?),
                    ClauseKind::Filter { .. } => object(),
                    ClauseKind::Finally | ClauseKind::Fault => State::default(),
                },
            ));
            if let ClauseKind::Filter { start } = clause.kind {
                open.push((start, object()));
            }
        }
        let mut seen: HashMap<u32, State> = HashMap::new();
        while let Some((offset, state)) = open.pop() {
            self.offset = offset;
            self.follow(offset, state, &mut seen, &mut open)?;
        }
        Ok(())
    }

    /// Follows the code until it jumps or meets something that was seen already.
    fn follow(
        &mut self,
        start: u32,
        mut state: State,
        seen: &mut HashMap<u32, State>,
        open: &mut Vec<(u32, State)>,
    ) -> Step {
        let body = self.body;
        let first = body
            .instructions
            .partition_point(|instruction| instruction.offset < start);
        let mut constrained = None;
        let mut is_read_only = false;
        for (index, instruction) in body.instructions.iter().enumerate().skip(first) {
            self.offset = instruction.offset;
            self.steps += 1 + state.numbers.len() / 16;
            if self.steps > MAX_STEPS {
                return Err("is too large to be checked".to_owned());
            }
            if self.targets.contains(&instruction.offset) {
                match seen.get_mut(&instruction.offset) {
                    None => drop(seen.insert(instruction.offset, state.clone())),
                    Some(known) => {
                        let merged = self.merge(known, &state)?;
                        if merged == *known {
                            return Ok(());
                        }
                        known.clone_from(&merged);
                        state = merged;
                    }
                }
            }
            if let (Opcode::Constrained, Operand::Token(token)) =
                (instruction.opcode, &instruction.operand)
            {
                constrained = Some(self.flow.known_token(*token)?);
                continue;
            }
            if instruction.opcode == Opcode::Readonly {
                is_read_only = true;
                continue;
            }
            self.step(index, instruction, constrained.take(), &mut state)?;
            if std::mem::take(&mut is_read_only) {
                self.protect(&mut state);
            }
            match &instruction.operand {
                Operand::Target(target) => open.push((*target, state.clone())),
                Operand::Switch(targets) => {
                    open.extend(targets.iter().map(|target| (*target, state.clone())))
                }
                _ => {}
            }
            if matches!(
                instruction.opcode,
                Opcode::Br
                    | Opcode::BrS
                    | Opcode::Leave
                    | Opcode::LeaveS
                    | Opcode::Ret
                    | Opcode::Throw
                    | Opcode::Rethrow
                    | Opcode::Endfinally
                    | Opcode::Endfilter
            ) {
                return Ok(());
            }
        }
        Err("runs past its end".to_owned())
    }

    fn merge(&self, known: &State, new: &State) -> Step<State> {
        if known.stack.len() != new.stack.len() {
            return Err("has paths that do not fit together".to_owned());
        }
        let stack = known
            .stack
            .iter()
            .zip(&new.stack)
            .map(|(a, b)| merge_kind(a, b))
            .collect::<Step<_>>()?;
        let numbers = known
            .numbers
            .iter()
            .filter(|(variable, number)| new.numbers.get(variable) == Some(number))
            .map(|(variable, number)| (*variable, number.clone()))
            .collect();
        Ok(State { stack, numbers })
    }

    /// After `readonly. ldelema`: .NET does not check the class of the elements then.
    fn protect(&self, state: &mut State) {
        if let Some(Kind::Ref {
            to, is_read_only, ..
        }) = state.stack.last_mut()
        {
            let is_final = to.is_value == Some(true)
                || to.ty == Type::String
                || to
                    .ty
                    .name()
                    .and_then(|name| self.flow.definition(name))
                    .is_some_and(|ty| ty.flags() & SEALED != 0);
            *is_read_only = !is_final;
        }
    }

    /// Whether the value of a variable is followed. Smaller types cut off what is put into them.
    fn is_tracked(&self, variable: usize) -> bool {
        !self.is_shared[variable] && matches!(self.variables[variable].ty, Type::I32 | Type::U32)
    }

    /// Finds loops like `for (int i = 0; i < 8; i++)`, in the one form the compiler gives `foreach` over an
    /// inline array: the only way into the body is the comparison at its end.
    fn find_counters(&self) -> HashMap<u32, i64> {
        use Opcode::*;
        let code = &self.body.instructions;
        let mut counters = HashMap::new();
        let mut jumps: Vec<(usize, usize)> = Vec::new();
        let position =
            |offset: u32| code.partition_point(|instruction| instruction.offset < offset);
        for (from, instruction) in code.iter().enumerate() {
            match &instruction.operand {
                Operand::Target(target) => jumps.push((from, position(*target))),
                Operand::Switch(targets) => {
                    jumps.extend(targets.iter().map(|target| (from, position(*target))))
                }
                _ => {}
            }
        }
        for clause in &self.body.clauses {
            jumps.push((position(clause.try_start), position(clause.handler_start)));
            if let ClauseKind::Filter { start } = clause.kind {
                jumps.push((position(clause.try_start), position(start)));
            }
        }
        let constant = |index: usize| match (code[index].opcode, &code[index].operand) {
            (LdcI4S | LdcI4, Operand::I32(value)) => Some(i64::from(*value)),
            (LdcI40 | LdcI41 | LdcI42 | LdcI43 | LdcI44 | LdcI45 | LdcI46 | LdcI47 | LdcI48, _) => {
                Some(i64::from(code[index].opcode as u16 - LdcI40 as u16))
            }
            _ => None,
        };
        let loads = |index: usize| match code[index].opcode {
            Ldloc0 | Ldloc1 | Ldloc2 | Ldloc3 | LdlocS | Ldloc => self.variable(&code[index]).ok(),
            _ => None,
        };
        let stores = |index: usize| match code[index].opcode {
            Stloc0 | Stloc1 | Stloc2 | Stloc3 | StlocS | Stloc => self.variable(&code[index]).ok(),
            _ => None,
        };
        for &(branch, start) in jumps
            .iter()
            .filter(|(from, _)| matches!(code[*from].opcode, Blt | BltS))
        {
            // `i = 0; goto test; start: ...; i = i + 1; test: if (i < end) goto start;`
            if start < 3 || branch < start + 6 {
                continue;
            }
            let (test, step) = (branch - 2, branch - 6);
            let (Some(counter), Some(end)) = (loads(test), constant(test + 1)) else {
                continue;
            };
            let is_loop = self.is_tracked(counter)
                && constant(start - 3) == Some(0)
                && stores(start - 2) == Some(counter)
                && jumps.contains(&(start - 1, test))
                && matches!(code[start - 1].opcode, Br | BrS)
                && loads(step) == Some(counter)
                && constant(step + 1) == Some(1)
                && code[step + 2].opcode == Add
                && stores(step + 3) == Some(counter);
            let is_closed = jumps.iter().all(|&(from, to)| {
                let is_inside = (start..=branch).contains(&from);
                match to {
                    _ if to == start - 1 || to == start - 2 => false,
                    _ if to == test => is_inside || from == start - 1,
                    _ if to > step && to <= branch => false,
                    _ => is_inside || !(start..=branch).contains(&to),
                }
            });
            if is_loop && is_closed && (start..step).all(|index| stores(index) != Some(counter)) {
                let used = (start..step).filter(|index| loads(*index) == Some(counter));
                counters.extend(used.map(|index| (code[index].offset, end)));
            }
        }
        counters
    }

    /// Of an instruction with an argument or local.
    fn variable(&self, instruction: &Instruction) -> Step<usize> {
        use Opcode::*;
        let code = instruction.opcode as u16;
        let short = |first: Opcode| usize::from(code - first as u16);
        let number = match instruction.operand {
            Operand::Variable(number) => usize::from(number),
            _ => 0,
        };
        let index = match instruction.opcode {
            Ldarg0 | Ldarg1 | Ldarg2 | Ldarg3 => short(Ldarg0),
            LdargS | Ldarg | LdargaS | Ldarga | StargS | Starg => number,
            Ldloc0 | Ldloc1 | Ldloc2 | Ldloc3 => self.locals_start + short(Ldloc0),
            Stloc0 | Stloc1 | Stloc2 | Stloc3 => self.locals_start + short(Stloc0),
            _ => self.locals_start + number,
        };
        let is_argument = matches!(
            instruction.opcode,
            Ldarg0 | Ldarg1 | Ldarg2 | Ldarg3 | LdargS | Ldarg | LdargaS | Ldarga | StargS | Starg
        );
        let end = if is_argument {
            self.locals_start
        } else {
            self.variables.len()
        };
        if index < end {
            Ok(index)
        } else {
            Err("uses a variable that does not exist".to_owned())
        }
    }

    /// What a value of a type looks like on the stack.
    fn value(&self, known: &Known, is_local: bool) -> Kind {
        match &known.ty {
            Type::Bool
            | Type::Char
            | Type::I8
            | Type::U8
            | Type::I16
            | Type::U16
            | Type::I32
            | Type::U32
            | Type::I64
            | Type::U64
            | Type::IntPtr
            | Type::UIntPtr
            | Type::Pointer(_)
            | Type::FunctionPointer(_) => ANY,
            Type::F32 | Type::F64 => Kind::Fraction,
            Type::ByRef(target) => Kind::Ref {
                to: self.flow.with_kind(target, None),
                variable: is_local.then_some(SOMEWHERE),
                is_read_only: false,
            },
            ty if self.flow.enum_size(ty).is_some() => ANY,
            ty => Kind::Object {
                types: vec![known.clone()],
                is_local: is_local && self.flow.is_ref_struct(ty),
                argument: None,
            },
        }
    }

    fn fits(&self, kind: &Kind, to: &Known) -> bool {
        match &to.ty {
            Type::ByRef(target) => {
                matches!(kind, Kind::Ref { to, is_read_only: false, .. } if to.ty == **target)
            }
            // Whoever takes a pointer is reported on its own.
            Type::Pointer(_) | Type::FunctionPointer(_) => true,
            Type::F32 | Type::F64 => *kind == Kind::Fraction,
            Type::Bool
            | Type::Char
            | Type::I8
            | Type::U8
            | Type::I16
            | Type::U16
            | Type::I32
            | Type::U32
            | Type::I64
            | Type::U64
            | Type::IntPtr
            | Type::UIntPtr => matches!(kind, Kind::Number(_)),
            ty if self.flow.enum_size(ty).is_some() => matches!(kind, Kind::Number(_)),
            _ => match kind {
                Kind::Null => {
                    to.is_value != Some(true)
                        && !matches!(to.ty, Type::TypeParam(_) | Type::MethodParam(_))
                }
                Kind::Object { types, .. } => types
                    .iter()
                    .all(|from| self.flow.is_assignable(from, to, self.method)),
                _ => false,
            },
        }
    }

    /// Whether something points into the memory of this method.
    fn points_here(&self, kind: &Kind) -> bool {
        matches!(
            kind,
            Kind::Ref {
                variable: Some(_),
                ..
            } | Kind::Object { is_local: true, .. }
                | Kind::Memory { .. }
        )
    }

    fn mark_local(&mut self, variable: usize) {
        if let Some(is_local) = self
            .is_local
            .get_mut(variable)
            .filter(|is_local| !**is_local)
        {
            *is_local = true;
            self.is_changed = true;
        }
    }

    /// Something local is put into what a `ref` points to.
    fn mark_target(&mut self, variable: Option<usize>) -> Step {
        match variable {
            // What `this` or an `out` parameter points to belongs to somebody else.
            Some(variable)
                if !matches!(
                    self.variables.get(variable).map(|known| &known.ty),
                    Some(Type::ByRef(_))
                ) =>
            {
                self.mark_local(variable);
                Ok(())
            }
            _ => Err("keeps a reference to memory that disappears when the method ends".to_owned()),
        }
    }

    /// Something is written through a `ref` or into an object.
    fn store_through(&mut self, target: &Kind, value: &Kind) -> Step {
        if !self.points_here(value) {
            return Ok(());
        }
        match target {
            Kind::Ref { variable, .. } => self.mark_target(*variable),
            _ => Err("keeps a reference to memory that disappears when the method ends".to_owned()),
        }
    }

    fn note_write(&mut self, variable: Option<usize>) {
        if let Some(argument) = variable.filter(|variable| *variable < self.locals_start) {
            self.written
                .entry(argument)
                .or_default()
                .insert(self.offset);
        }
    }

    fn step(
        &mut self,
        index: usize,
        instruction: &Instruction,
        constrained: Option<Known>,
        state: &mut State,
    ) -> Step {
        use Opcode::*;
        let flow = self.flow;
        let token = || match instruction.operand {
            Operand::Token(token) => Ok(token),
            _ => Err("has an instruction without its operand".to_owned()),
        };
        let confused = || "treats data as another type than it is".to_owned();
        let raw = || "accesses memory through an address".to_owned();
        let opcode = instruction.opcode;
        match opcode {
            Nop | Break | Volatile | Tail | Readonly | Br | BrS | Endfinally | Rethrow => {}
            Leave | LeaveS => state.stack.clear(),
            Constrained => {}

            Ldarg0 | Ldarg1 | Ldarg2 | Ldarg3 | LdargS | Ldarg | Ldloc0 | Ldloc1 | Ldloc2
            | Ldloc3 | LdlocS | Ldloc => {
                let variable = self.variable(instruction)?;
                let mut kind = self.value(&self.variables[variable], self.is_local[variable]);
                if let Some(end) = self.counters.get(&instruction.offset) {
                    kind = Kind::Number(Number::Below(*end));
                } else if let Some(number) = state.numbers.get(&variable) {
                    kind = Kind::Number(number.clone());
                }
                match &mut kind {
                    Kind::Ref {
                        variable: place, ..
                    } if self.is_scoped.get(variable) == Some(&true) => {
                        *place = Some(variable);
                    }
                    Kind::Object { argument, .. } if variable < self.locals_start => {
                        *argument = Some(variable)
                    }
                    _ => {}
                }
                state.stack.push(kind);
            }
            LdargaS | Ldarga | LdlocaS | Ldloca => {
                let variable = self.variable(instruction)?;
                state.stack.push(Kind::Ref {
                    to: self.variables[variable].clone(),
                    variable: Some(variable),
                    is_read_only: false,
                });
            }
            StargS | Starg | Stloc0 | Stloc1 | Stloc2 | Stloc3 | StlocS | Stloc => {
                let variable = self.variable(instruction)?;
                let value = pop(state)?;
                if !self.fits(&value, &self.variables[variable]) {
                    return Err(confused());
                }
                if self.points_here(&value) {
                    self.mark_local(variable);
                }
                self.note_write(Some(variable));
                forget(state, index);
                state.numbers.remove(&variable);
                if let Kind::Number(number) = value
                    && self.is_tracked(variable)
                {
                    let known = match number {
                        Number::Constant(value) if i32::try_from(value).is_ok() => number,
                        Number::Variable(_) => number,
                        _ => Number::Variable(index),
                    };
                    state.numbers.insert(variable, known);
                }
            }

            Ldnull => state.stack.push(Kind::Null),
            LdcI4M1 | LdcI40 | LdcI41 | LdcI42 | LdcI43 | LdcI44 | LdcI45 | LdcI46 | LdcI47
            | LdcI48 => {
                let value = i64::from(opcode as u16) - i64::from(LdcI40 as u16);
                state.stack.push(Kind::Number(Number::Constant(value)));
            }
            LdcI4S | LdcI4 | LdcI8 => {
                let value = match instruction.operand {
                    Operand::I32(value) => i64::from(value),
                    Operand::I64(value) => value,
                    _ => return Err("has an instruction without its operand".to_owned()),
                };
                state.stack.push(Kind::Number(Number::Constant(value)));
            }
            LdcR4 | LdcR8 => state.stack.push(Kind::Fraction),
            Ldstr => state
                .stack
                .push(object(flow.with_kind(&Type::String, None))),
            Sizeof => state
                .stack
                .push(Kind::Number(Number::SizeOf(flow.known_token(token()?)?.ty))),
            Ldtoken => {
                let token = token()?;
                let what = match token.table() {
                    Some(Table::TypeDef | Table::TypeRef | Table::TypeSpec) => {
                        "System.RuntimeTypeHandle"
                    }
                    Some(Table::Field) => "System.RuntimeFieldHandle",
                    _ => match flow
                        .assembly
                        .resolve_member(token)
                        .map(|member| member.signature)
                    {
                        Ok(MemberSig::Field(_)) => "System.RuntimeFieldHandle",
                        _ => "System.RuntimeMethodHandle",
                    },
                };
                state
                    .stack
                    .push(object(plain(Type::Class(TypeName::new("", what)))));
            }
            Dup => {
                let value = pop(state)?;
                state.stack.extend([value.clone(), value]);
            }
            Pop | Brtrue | BrtrueS | Brfalse | BrfalseS | Switch | Endfilter => drop(pop(state)?),
            Beq | BeqS | Bge | BgeS | Bgt | BgtS | Ble | BleS | Blt | BltS | BneUn | BneUnS
            | BgeUn | BgeUnS | BgtUn | BgtUnS | BleUn | BleUnS | BltUn | BltUnS => {
                pop(state)?;
                pop(state)?;
            }
            Ceq | Cgt | CgtUn | Clt | CltUn => {
                pop(state)?;
                pop(state)?;
                state.stack.push(ANY);
            }

            Add | Sub | Mul | Div | DivUn | Rem | RemUn | And | Or | Xor | Shl | Shr | ShrUn
            | AddOvf | AddOvfUn | MulOvf | MulOvfUn | SubOvf | SubOvfUn => {
                let (right, left) = (pop(state)?, pop(state)?);
                state.stack.push(self.calculate(opcode, left, right)?);
            }
            Neg | Not | Ckfinite => {
                let value = pop(state)?;
                state.stack.push(match value {
                    Kind::Fraction => Kind::Fraction,
                    Kind::Number(_) => ANY,
                    _ => return Err(raw()),
                });
            }
            ConvR4 | ConvR8 | ConvRUn => {
                self.pop_calculable(state)?;
                state.stack.push(Kind::Fraction);
            }
            // An address-sized number is what `stackalloc` takes. It cannot get smaller this way.
            ConvU | ConvI | ConvU8 | ConvI8 | ConvOvfU | ConvOvfI | ConvOvfUUn | ConvOvfIUn => {
                let value = self.pop_calculable(state)?;
                state.stack.push(match value {
                    Kind::Number(number) => Kind::Number(number),
                    _ => ANY,
                });
            }
            ConvI1 | ConvI2 | ConvI4 | ConvU1 | ConvU2 | ConvU4 | ConvOvfI1 | ConvOvfU1
            | ConvOvfI2 | ConvOvfU2 | ConvOvfI4 | ConvOvfU4 | ConvOvfI8 | ConvOvfU8
            | ConvOvfI1Un | ConvOvfI2Un | ConvOvfI4Un | ConvOvfI8Un | ConvOvfU1Un | ConvOvfU2Un
            | ConvOvfU4Un | ConvOvfU8Un => {
                self.pop_calculable(state)?;
                state.stack.push(ANY);
            }

            LdindI1 | LdindU1 | LdindI2 | LdindU2 | LdindI4 | LdindU4 | LdindI8 | LdindI
            | LdindR4 | LdindR8 | LdindRef => {
                let Kind::Ref { to, variable, .. } = pop(state)? else {
                    return Err(raw());
                };
                if !self.has_shape(&to, opcode) {
                    return Err(confused());
                }
                let is_local =
                    variable.is_some_and(|variable| self.is_local.get(variable) != Some(&false));
                state.stack.push(self.value(&to, is_local));
            }
            StindI1 | StindI2 | StindI4 | StindI8 | StindI | StindR4 | StindR8 | StindRef => {
                let (value, target) = (pop(state)?, pop(state)?);
                match &target {
                    Kind::Memory { size, offset }
                        if self.has_room(size, *offset, shape(opcode).1) =>
                    {
                        if !matches!(value, Kind::Number(_)) && value != Kind::Fraction {
                            return Err(confused());
                        }
                    }
                    Kind::Ref {
                        to,
                        variable,
                        is_read_only: false,
                    } if self.has_shape(to, opcode) => {
                        if !self.fits(&value, to) {
                            return Err(confused());
                        }
                        self.note_write(*variable);
                        self.store_through(&target, &value)?;
                    }
                    Kind::Ref { .. } => return Err(confused()),
                    _ => return Err(raw()),
                }
            }
            Ldobj | Initobj => {
                let wanted = flow.known_token(token()?)?;
                let target = pop(state)?;
                let Kind::Ref {
                    to,
                    variable,
                    is_read_only,
                } = target
                else {
                    return Err(raw());
                };
                if to.ty != wanted.ty || is_read_only && opcode == Initobj {
                    return Err(confused());
                }
                if opcode == Ldobj {
                    let is_local = variable
                        .is_some_and(|variable| self.is_local.get(variable) != Some(&false));
                    state.stack.push(self.value(&to, is_local));
                } else {
                    self.note_write(variable);
                }
            }
            Stobj => {
                let wanted = flow.known_token(token()?)?;
                let (value, target) = (pop(state)?, pop(state)?);
                match &target {
                    Kind::Ref {
                        to,
                        variable,
                        is_read_only: false,
                    } if to.ty == wanted.ty && self.fits(&value, to) => {
                        self.note_write(*variable);
                        self.store_through(&target, &value)?;
                    }
                    Kind::Memory { size, offset }
                        if flow
                            .size(&wanted.ty)
                            .is_some_and(|bytes| self.has_room(size, *offset, bytes)) =>
                    {
                        if !self.fits(&value, &wanted) {
                            return Err(confused());
                        }
                    }
                    Kind::Ref { .. } => return Err(confused()),
                    _ => return Err(raw()),
                }
            }
            Cpobj => {
                let wanted = flow.known_token(token()?)?;
                for _ in 0..2 {
                    if !matches!(pop(state)?, Kind::Ref { to, variable: None, is_read_only: false } if to.ty == wanted.ty)
                    {
                        return Err(confused());
                    }
                }
            }

            Castclass | Isinst => {
                let wanted = flow.known_token(token()?)?;
                if !is_object(&pop(state)?) {
                    return Err(confused());
                }
                let is_boxed = wanted.is_value == Some(true)
                    || matches!(wanted.ty, Type::TypeParam(_) | Type::MethodParam(_));
                state.stack.push(object(Known { is_boxed, ..wanted }));
            }
            Unbox | UnboxAny => {
                let wanted = flow.known_token(token()?)?;
                if !is_object(&pop(state)?) {
                    return Err(confused());
                }
                state.stack.push(match opcode {
                    Unbox => Kind::Ref {
                        to: wanted,
                        variable: None,
                        is_read_only: false,
                    },
                    _ => self.value(&wanted, false),
                });
            }
            Opcode::Box => {
                let wanted = flow.known_token(token()?)?;
                if !self.fits(&pop(state)?, &wanted) {
                    return Err(confused());
                }
                let is_boxed = wanted.is_value != Some(false);
                state.stack.push(object(Known { is_boxed, ..wanted }));
            }
            Throw => {
                if !is_object(&pop(state)?) {
                    return Err(confused());
                }
            }

            Newarr => {
                let element = flow.known_token(token()?)?;
                self.pop_calculable(state)?;
                state
                    .stack
                    .push(object(flow.with_kind(&Type::array(element.ty), None)));
            }
            Ldlen => {
                self.pop_array(state)?;
                state.stack.push(ANY);
            }
            Ldelema | Ldelem => {
                let wanted = flow.known_token(token()?)?;
                self.pop_calculable(state)?;
                let is_same = |element: &Ty| {
                    let element = flow.with_kind(element, None);
                    element.ty == wanted.ty
                        || element.is_value != Some(true)
                            && flow.is_assignable(&element, &wanted, self.method)
                };
                if !self.pop_array(state)?.iter().all(is_same) {
                    return Err(confused());
                }
                state.stack.push(match opcode {
                    Ldelema => Kind::Ref {
                        to: wanted,
                        variable: None,
                        is_read_only: false,
                    },
                    _ => self.value(&wanted, false),
                });
            }
            LdelemI1 | LdelemU1 | LdelemI2 | LdelemU2 | LdelemI4 | LdelemU4 | LdelemI8
            | LdelemI | LdelemR4 | LdelemR8 | LdelemRef => {
                self.pop_calculable(state)?;
                let elements = self.pop_array(state)?;
                let elements: Vec<Known> = elements
                    .iter()
                    .map(|element| flow.with_kind(element, None))
                    .collect();
                if !elements
                    .iter()
                    .all(|element| self.has_shape(element, opcode))
                {
                    return Err(confused());
                }
                state.stack.push(match opcode {
                    LdelemR4 | LdelemR8 => Kind::Fraction,
                    // Nothing comes out of an array that is always null.
                    LdelemRef if elements.is_empty() => Kind::Null,
                    LdelemRef => Kind::Object {
                        types: elements,
                        is_local: false,
                        argument: None,
                    },
                    _ => ANY,
                });
            }
            Stelem => {
                let wanted = flow.known_token(token()?)?;
                let value = pop(state)?;
                self.pop_calculable(state)?;
                if !self.fits(&value, &wanted)
                    || !self
                        .pop_array(state)?
                        .iter()
                        .all(|element| *element == wanted.ty)
                {
                    return Err(confused());
                }
            }
            StelemRef => {
                // .NET itself checks whether the object fits into the array.
                let value = pop(state)?;
                self.pop_calculable(state)?;
                let elements = self.pop_array(state)?;
                if !is_object(&value)
                    || !elements
                        .iter()
                        .all(|element| self.has_shape(&flow.with_kind(element, None), opcode))
                {
                    return Err(confused());
                }
            }
            StelemI1 | StelemI2 | StelemI4 | StelemI8 | StelemI | StelemR4 | StelemR8 => {
                let value = pop(state)?;
                self.pop_calculable(state)?;
                let elements = self.pop_array(state)?;
                let is_right =
                    |element: &Ty| self.has_shape(&flow.with_kind(element, None), opcode);
                if !elements.iter().all(is_right)
                    || !matches!(value, Kind::Number(_)) && value != Kind::Fraction
                {
                    return Err(confused());
                }
            }

            Ldsfld | Ldsflda => {
                let token = token()?;
                let field = flow.target(token)?;
                state.stack.push(match opcode {
                    Ldsfld => self.value(&field.ret, false),
                    _ => match self.data_size(token, &field.ret) {
                        Some(size) => Kind::Data { size },
                        None => Kind::Ref {
                            to: field.ret.clone(),
                            variable: None,
                            is_read_only: false,
                        },
                    },
                });
            }
            Stsfld => {
                let field = flow.target(token()?)?;
                if !self.fits(&pop(state)?, &field.ret) {
                    return Err(confused());
                }
            }
            Ldfld | Ldflda => {
                let field = flow.target(token()?)?;
                let owner = pop(state)?;
                let variable = self.owner_of(&owner, &field)?;
                let is_local = match &owner {
                    Kind::Object { is_local, .. } => *is_local,
                    _ => {
                        variable.is_some_and(|variable| self.is_local.get(variable) != Some(&false))
                    }
                };
                state.stack.push(match (opcode, &field.ret.ty) {
                    (Ldflda, _) => Kind::Ref {
                        to: field.ret.clone(),
                        variable,
                        is_read_only: false,
                    },
                    _ => self.value(&field.ret, is_local),
                });
            }
            Stfld => {
                let field = flow.target(token()?)?;
                let (value, owner) = (pop(state)?, pop(state)?);
                let variable = self.owner_of(&owner, &field)?;
                if !self.fits(&value, &field.ret) {
                    return Err(confused());
                }
                self.note_write(variable);
                self.store_through(&owner, &value)?;
            }

            Ldftn => state.stack.push(Kind::Function(flow.target(token()?)?)),
            Ldvirtftn => {
                let target = flow.target(token()?)?;
                let owner = pop(state)?;
                if !is_object(&owner) || !self.fits(&owner, &target.declaring) {
                    return Err(confused());
                }
                state.stack.push(Kind::Function(target));
            }
            Call | Callvirt | Newobj => {
                let target = flow.target(token()?)?;
                self.call(opcode, &target, constrained, state)?;
            }
            Ret => {
                if self.ret.ty != Type::Void {
                    let value = pop(state)?;
                    if !self.fits(&value, &self.ret) {
                        return Err(confused());
                    }
                    if self.points_here(&value) {
                        return Err(
                            "returns a reference to memory that disappears when the method ends"
                                .to_owned(),
                        );
                    }
                }
            }

            Localloc => match self.pop_calculable(state)? {
                Kind::Number(size) => state.stack.push(Kind::Memory { size, offset: 0 }),
                _ => return Err(raw()),
            },
            // The compiler fills `stackalloc` this way.
            Cpblk | Initblk => {
                let (size, source, target) = (pop(state)?, pop(state)?, pop(state)?);
                let Kind::Number(Number::Constant(size)) = size else {
                    return Err(raw());
                };
                let has_source = match source {
                    Kind::Data { size: available } => {
                        opcode == Cpblk && size <= i64::from(available)
                    }
                    Kind::Number(_) => opcode == Initblk,
                    _ => false,
                };
                match target {
                    Kind::Memory {
                        size: available,
                        offset,
                    } if has_source && size >= 0 && self.has_room(&available, offset, size) => {}
                    _ => return Err(raw()),
                }
            }
            Calli | Jmp => return Err("calls code through an address".to_owned()),
            // Before the block copy of a `stackalloc` with values.
            Unaligned
                if self
                    .body
                    .instructions
                    .get(index + 1)
                    .is_some_and(|next| next.opcode == Cpblk) => {}
            Arglist | Mkrefany | Refanyval | Refanytype | Unaligned | No => {
                return Err(format!(
                    "uses the instruction `{}`, which C# only has for unsafe code",
                    opcode.name()
                ));
            }
        }
        Ok(())
    }

    /// Whether numbers of this size fit into what an array or `ref` points to.
    fn has_shape(&self, to: &Known, opcode: Opcode) -> bool {
        let (family, bytes) = shape(opcode);
        let is_fraction = |ty: &Ty| matches!(ty, Type::F32 | Type::F64);
        match family {
            Family::Object => {
                to.is_value != Some(true) && matches!(self.value(to, false), Kind::Object { .. })
            }
            _ => {
                self.flow.size(&to.ty) == Some(bytes)
                    && is_fraction(&to.ty) == (family == Family::Fraction)
            }
        }
    }

    fn has_room(&self, size: &Number, offset: i64, bytes: i64) -> bool {
        matches!(size, Number::Constant(size) if offset >= 0 && offset.checked_add(bytes).is_some_and(|end| end <= *size))
    }

    fn pop_calculable(&self, state: &mut State) -> Step<Kind> {
        let value = pop(state)?;
        if value == Kind::Fraction || matches!(value, Kind::Number(_)) {
            Ok(value)
        } else {
            Err("turns a reference into a number".to_owned())
        }
    }

    /// Element types, several after branches, none for null.
    fn pop_array(&self, state: &mut State) -> Step<Vec<Ty>> {
        match pop(state)? {
            Kind::Null => Ok(Vec::new()),
            Kind::Object { types, .. } => types
                .into_iter()
                .map(|known| match known.ty {
                    Type::Array(element) => Ok(*element),
                    _ => Err("uses something else as an array".to_owned()),
                })
                .collect(),
            _ => Err("uses something else as an array".to_owned()),
        }
    }

    fn calculate(&self, opcode: Opcode, left: Kind, right: Kind) -> Step<Kind> {
        if let (Kind::Memory { size, offset }, Kind::Number(Number::Constant(step)), Opcode::Add) =
            (&left, &right, opcode)
        {
            let offset = offset
                .checked_add(*step)
                .ok_or("calculates with an address")?;
            return Ok(Kind::Memory {
                size: size.clone(),
                offset,
            });
        }
        match (left, right) {
            (Kind::Fraction, Kind::Fraction) => Ok(Kind::Fraction),
            (Kind::Number(a), Kind::Number(b)) if opcode == Opcode::MulOvfUn => {
                Ok(Kind::Number(match (a, b) {
                    (Number::Constant(a), Number::Constant(b)) if a >= 0 && b >= 0 => {
                        a.checked_mul(b).map_or(Number::Any, Number::Constant)
                    }
                    (a, b) => Number::Product(a.into(), b.into()),
                }))
            }
            (Kind::Number(_), Kind::Number(_)) => Ok(ANY),
            _ => Err("calculates with an address".to_owned()),
        }
    }

    /// Size of constant data in the DLL that a static field stands for.
    fn data_size(&self, token: Token, ty: &Known) -> Option<u32> {
        let field = self
            .flow
            .assembly
            .field(token)
            .filter(|field| field.flags() & HAS_DATA != 0)?;
        debug_assert!(field.is_static());
        match self.flow.size(&ty.ty) {
            Some(size) => u32::try_from(size).ok(),
            None => self
                .flow
                .definition(ty.ty.name()?)?
                .layout()
                .map(|(_, size)| size),
        }
    }

    /// Checks the object a field belongs to. Returns the variable a `ref` to the field would point into.
    fn owner_of(&self, owner: &Kind, field: &Target) -> Step<Option<usize>> {
        match owner {
            Kind::Ref { to, variable, .. }
                if to.ty == field.declaring.ty && to.is_value != Some(false) =>
            {
                Ok(*variable)
            }
            Kind::Object { .. } | Kind::Null if self.fits(owner, &field.declaring) => Ok(None),
            Kind::Ref { .. } | Kind::Object { .. } => {
                Err("treats data as another type than it is".to_owned())
            }
            _ => Err("accesses memory through an address".to_owned()),
        }
    }

    fn call(
        &mut self,
        opcode: Opcode,
        target: &Rc<Target>,
        constrained: Option<Known>,
        state: &mut State,
    ) -> Step {
        let flow = self.flow;
        let count = target.params.len();
        if state.stack.len() < count {
            return Err("takes more from the stack than there is".to_owned());
        }
        let arguments = state.stack.split_off(state.stack.len() - count);
        let declaring = &target.declaring;
        let is_span_of_memory = is_span(&declaring.ty)
            && target.name == ".ctor"
            && matches!(
                target.params.first().map(|param| &param.ty),
                Some(Type::Pointer(_))
            );
        if is_span_of_memory {
            self.check_span(&declaring.ty, &arguments)?;
        } else if let [owner, function] = &arguments[..]
            && target.name == ".ctor"
            && matches!(&target.params[..], [first, second] if first.ty == Type::Object && second.ty == Type::IntPtr)
        {
            self.check_delegate(&declaring.ty, owner, function)?;
        } else {
            for (argument, param) in arguments.iter().zip(&target.params) {
                if !self.fits(argument, param) {
                    return Err(format!(
                        "passes `{}` something of another type",
                        target.name
                    ));
                }
            }
        }
        if let Some(helper) = target.helper {
            self.check_helper(helper, target, &arguments)?;
        }

        let holds_local = |variable: usize| self.is_local.get(variable) != Some(&false);
        // Nothing can keep a `ref` to a `ref struct`, only copy what is in it.
        let is_scoped = |index: usize| {
            target
                .is_scoped
                .as_ref()
                .is_some_and(|scoped| scoped[index])
        };
        let kept = || {
            arguments
                .iter()
                .enumerate()
                .filter(|(index, _)| !is_scoped(*index))
                .map(|(_, argument)| argument)
        };
        let mut is_local = kept().any(|argument| match argument {
            Kind::Ref {
                to,
                variable: Some(variable),
                ..
            } if flow.is_ref_struct(&to.ty) => holds_local(*variable),
            _ => self.points_here(argument),
        });
        let mut is_result_local = kept().any(|argument| self.points_here(argument));
        let mut owner = None;
        if opcode != Opcode::Newobj && target.has_this {
            let this = pop(state)?;
            let is_right = match (&this, &constrained) {
                (Kind::Ref { to, .. }, Some(wanted)) => to.ty == wanted.ty,
                (Kind::Ref { to, .. }, None) => {
                    to.ty == declaring.ty && declaring.is_value != Some(false)
                }
                (Kind::Object { types, .. }, None) => {
                    types
                        .iter()
                        .all(|known| known.is_boxed || known.is_value != Some(true))
                        && self.fits(&this, declaring)
                }
                (Kind::Null, _) => true,
                _ => false,
            };
            if !is_right {
                return Err(format!(
                    "calls `{}` on something of another type",
                    target.name
                ));
            }
            match this {
                Kind::Ref { variable: None, .. } => owner = Some(None),
                Kind::Ref {
                    variable: Some(variable),
                    ..
                } => {
                    // What the object holds can end up in the arguments as well.
                    is_local |= holds_local(variable);
                    is_result_local |= holds_local(variable) || target.is_unscoped;
                    // `size = new(3, 4)` and `size.Width = 3`. What other methods do is not known.
                    if target.name == ".ctor" || target.name.starts_with("set_") {
                        self.note_write(Some(variable));
                    }
                    owner = Some(Some(variable));
                }
                Kind::Object {
                    is_local: is_owner_local,
                    argument,
                    ..
                } => {
                    is_local |= is_owner_local;
                    is_result_local |= is_owner_local;
                    if argument.is_some()
                        && target.name.starts_with("set_")
                        && flow.is_struct_of_game(&declaring.ty)
                    {
                        self.note_write(argument);
                    }
                }
                _ => {}
            }
        }
        if is_local {
            // The method may have kept the reference in one of the variables it can write to.
            let mut keepers: Vec<Option<usize>> = arguments
                .iter()
                .filter_map(|argument| match argument {
                    Kind::Ref { to, variable, .. } if flow.is_ref_struct(&to.ty) => Some(*variable),
                    _ => None,
                })
                .collect();
            let is_fixed = is_span(&declaring.ty) && target.name != ".ctor";
            keepers.extend(owner.filter(|_| !is_fixed && flow.is_ref_struct(&declaring.ty)));
            for variable in keepers {
                let result = self.mark_target(variable);
                // Whether a method of .NET keeps it is not known, and the usual ones do not.
                if target.is_scoped.is_some() {
                    result?;
                }
            }
        }
        if opcode == Opcode::Newobj {
            let made = Known {
                is_boxed: false,
                ..declaring.clone()
            };
            state.stack.push(self.value(&made, is_result_local));
        } else if target.ret.ty != Type::Void {
            state.stack.push(self.value(&target.ret, is_result_local));
        }
        Ok(())
    }

    /// `new Span<T>(void*, int)`: is there as much memory as the span says?
    fn check_span(&self, span: &Ty, arguments: &[Kind]) -> Step {
        let Type::Generic {
            arguments: element,
            name,
            ..
        } = span
        else {
            return Err("makes a span of nothing".into());
        };
        let element = &element[0];
        let bytes = self.flow.size(element);
        let has_room = match arguments {
            [Kind::Memory { size, offset: 0 }, Kind::Number(length)] => match (size, length, bytes)
            {
                (Number::Constant(size), Number::Constant(length), Some(bytes)) => {
                    *length >= 0
                        && length
                            .checked_mul(bytes)
                            .is_some_and(|needed| needed <= *size)
                }
                (size, length, bytes) => {
                    let is_element = |number: &Number| match number {
                        Number::Constant(size) => Some(*size) == bytes,
                        Number::SizeOf(ty) => ty == element,
                        _ => false,
                    };
                    !matches!(length, Number::Any | Number::Below(_))
                        && (size == length && bytes == Some(1)
                            || size == length && *length == Number::Constant(0)
                            || matches!(size, Number::Product(a, b)
                                if **a == *length && is_element(b) || **b == *length && is_element(a)))
                }
            },
            // Nobody can write through it, so that the data stays constant.
            [Kind::Data { size }, Kind::Number(Number::Constant(length))] => {
                let needed = bytes.and_then(|bytes| length.checked_mul(bytes));
                &*name.name == "System.ReadOnlySpan`1"
                    && *length >= 0
                    && needed.is_some_and(|needed| needed <= i64::from(*size))
            }
            [
                Kind::Number(Number::Constant(0)) | Kind::Null,
                Kind::Number(Number::Constant(0)),
            ] => true,
            _ => false,
        };
        if has_room {
            Ok(())
        } else {
            Err("makes a span over memory of unknown size".to_owned())
        }
    }

    fn check_delegate(&self, delegate: &Ty, owner: &Kind, function: &Kind) -> Step {
        let Kind::Function(target) = function else {
            return Err("calls code through an address".to_owned());
        };
        let wrong = || "makes a delegate from a method with other parameters".to_owned();
        if target.helper.is_some() {
            return Err("takes the address of a method the compiler made".to_owned());
        }
        let mut params = target.params.as_slice();
        if target.has_this {
            // A method of a struct gets the struct inside its box.
            let is_box = matches!(owner, Kind::Object { types, .. }
                if types.iter().all(|known| known.is_boxed && known.ty == target.declaring.ty));
            let class = Known {
                is_value: Some(false),
                ..target.declaring.clone()
            };
            if !is_box && !(is_object(owner) && self.fits(owner, &class)) {
                return Err(wrong());
            }
        }
        let (given, ret) = self.flow.invoke_signature(delegate).ok_or_else(wrong)?;
        if !target.has_this && params.len() == given.len() + 1 {
            // The object is the first argument, as for extension methods.
            let (first, rest) = params.split_first().ok_or_else(wrong)?;
            if !self.fits(owner, first) {
                return Err(wrong());
            }
            params = rest;
        } else if !target.has_this && *owner != Kind::Null {
            return Err(wrong());
        }
        let is_same =
            |from: &Known, to: &Known| from.ty == to.ty || self.fits(&self.value(from, false), to);
        let fits = params.len() == given.len()
            && given.iter().zip(params).all(|(from, to)| is_same(from, to))
            && is_same(&target.ret, &ret);
        if fits { Ok(()) } else { Err(wrong()) }
    }

    fn check_helper(&self, helper: Helper, target: &Target, arguments: &[Kind]) -> Step {
        let [array, element] = &target.arguments[..] else {
            return Err("uses an inline array wrongly".to_owned());
        };
        let known = self
            .flow
            .inline_array(array)
            .filter(|(real, _)| real == element);
        let is_right = known.is_some_and(|(_, length)| match (helper, arguments.get(1)) {
            (Helper::First, _) => length > 0,
            (Helper::Span, Some(Kind::Number(Number::Constant(count)))) => {
                (0..=length).contains(count)
            }
            (Helper::Element, Some(Kind::Number(Number::Constant(index)))) => {
                (0..length).contains(index)
            }
            (Helper::Element, Some(Kind::Number(Number::Below(end)))) => *end <= length,
            _ => false,
        });
        if is_right {
            Ok(())
        } else {
            Err("uses an inline array beyond its end".to_owned())
        }
    }
}

fn pop(state: &mut State) -> Step<Kind> {
    state
        .stack
        .pop()
        .ok_or_else(|| "takes more from the stack than there is".to_owned())
}

fn object(known: Known) -> Kind {
    Kind::Object {
        types: vec![known],
        is_local: false,
        argument: None,
    }
}

fn is_object(kind: &Kind) -> bool {
    let is_param = |known: &Known| matches!(known.ty, Type::TypeParam(_) | Type::MethodParam(_));
    match kind {
        Kind::Null => true,
        Kind::Object { types, .. } => types
            .iter()
            .all(|known| known.is_boxed || known.is_value != Some(true) && !is_param(known)),
        _ => false,
    }
}

/// A store gives its variable a new value, so older ones with the same mark are no longer the same.
fn forget(state: &mut State, store: usize) {
    fn mentions(number: &Number, store: usize) -> bool {
        match number {
            Number::Variable(position) => *position == store,
            Number::Product(a, b) => mentions(a, store) || mentions(b, store),
            _ => false,
        }
    }
    state.numbers.retain(|_, number| !mentions(number, store));
    for kind in &mut state.stack {
        match kind {
            Kind::Number(number) | Kind::Memory { size: number, .. } if mentions(number, store) => {
                *number = Number::Any
            }
            _ => {}
        }
    }
}

fn merge_kind(a: &Kind, b: &Kind) -> Step<Kind> {
    if a == b {
        return Ok(a.clone());
    }
    Ok(match (a, b) {
        (Kind::Number(_), Kind::Number(_)) => ANY,
        (Kind::Null, other @ Kind::Object { .. }) | (other @ Kind::Object { .. }, Kind::Null)
            if is_object(other) =>
        {
            other.clone()
        }
        (
            Kind::Object {
                types: a,
                is_local: x,
                argument: first,
            },
            Kind::Object {
                types: b,
                is_local: y,
                argument: second,
            },
        ) => {
            let mut types = a.clone();
            types.extend(b.iter().filter(|known| !a.contains(known)).cloned());
            let is_mixed = types.len() > a.len() || types.len() > b.len();
            let argument = first.filter(|_| first == second);
            let merged = Kind::Object {
                types,
                is_local: *x || *y,
                argument,
            };
            if is_mixed && !is_object(&merged) {
                return Err("has paths that do not fit together".to_owned());
            }
            match &merged {
                Kind::Object { types, .. } if types.len() > MAX_CLASSES => {
                    return Err("is too large to be checked".to_owned());
                }
                _ => merged,
            }
        }
        (
            Kind::Ref {
                to: a,
                variable: x,
                is_read_only: first,
            },
            Kind::Ref {
                to: b,
                variable: y,
                is_read_only: second,
            },
        ) if a.ty == b.ty => {
            let variable = if x == y {
                *x
            } else {
                x.or(*y).map(|_| SOMEWHERE)
            };
            Kind::Ref {
                to: a.clone(),
                variable,
                is_read_only: *first || *second,
            }
        }
        _ => return Err("has paths that do not fit together".to_owned()),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Family {
    Number,
    Fraction,
    Object,
}

/// What an instruction for one element reads or writes, with its size.
fn shape(opcode: Opcode) -> (Family, i64) {
    use Opcode::*;
    match opcode {
        LdindI1 | LdindU1 | StindI1 | LdelemI1 | LdelemU1 | StelemI1 => (Family::Number, 1),
        LdindI2 | LdindU2 | StindI2 | LdelemI2 | LdelemU2 | StelemI2 => (Family::Number, 2),
        LdindI4 | LdindU4 | StindI4 | LdelemI4 | LdelemU4 | StelemI4 => (Family::Number, 4),
        LdindI8 | StindI8 | LdelemI8 | StelemI8 | LdindI | StindI | LdelemI | StelemI => {
            (Family::Number, 8)
        }
        LdindR4 | StindR4 | LdelemR4 | StelemR4 => (Family::Fraction, 4),
        LdindR8 | StindR8 | LdelemR8 | StelemR8 => (Family::Fraction, 8),
        _ => (Family::Object, 8),
    }
}
