//! Methods, fields, properties and events of one type.

use crate::interop::{Direction, GameCall, MAX_PARAMETERS, method_flags};
use crate::types::{Shape, substitute};
use crate::{Generator, Reason, names};
use patchbay_clr::{
    Code, Constant, MethodDefinition, MethodSig, Opcode, ParamDefinition, PropertySig, Token, Type,
    TypeDefinition, Value,
};
use patchbay_gameapi::{self as gameapi, FieldDef, MethodDef, TypeId, TypeKind, TypeSig, flags};
use std::collections::{HashMap, HashSet};

/// ECMA-335 `FieldAttributes`.
mod field_flags {
    pub const PUBLIC: u16 = 6;
    pub const STATIC: u16 = 0x10;
    pub const LITERAL: u16 = 0x40;
    pub const HAS_DEFAULT: u16 = 0x8000;
    /// `SPECIAL_NAME` and `RT_SPECIAL_NAME`.
    pub const ENUM_VALUE: u16 = 0x600;
}

/// The names in use inside one type.
#[derive(Default)]
struct Scope {
    /// Everything that is no method.
    names: HashSet<String>,
    methods: HashSet<Overload>,
    method_names: HashSet<String>,
    indexers: HashMap<String, HashSet<Vec<Type>>>,
}

/// What C# tells two methods of one type apart by. `Void` stands for any result except in
/// conversions, which can differ in nothing else.
type Overload = (String, u32, Vec<Type>, Type);

impl Scope {
    fn take_method(&mut self, name: &str, signature: &MethodSig) -> bool {
        let is_conversion = matches!(name, "op_Implicit" | "op_Explicit");
        let ret = if is_conversion {
            signature.ret.clone()
        } else {
            Type::Void
        };
        let overload = (
            name.to_owned(),
            signature.generic_count,
            signature.params.clone(),
            ret,
        );
        let free = !self.names.contains(name) && self.methods.insert(overload);
        if free {
            self.method_names.insert(name.to_owned());
        }
        free
    }

    fn take_name(&mut self, name: &str) -> bool {
        !self.method_names.contains(name) && self.names.insert(name.to_owned())
    }

    /// Properties with parameters can be overloaded like methods.
    fn take_indexer(&mut self, name: &str, params: &[Type]) -> bool {
        if !self.indexers.contains_key(name) && !self.take_name(name) {
            return false;
        }
        self.indexers
            .entry(name.to_owned())
            .or_default()
            .insert(params.to_vec())
    }

    /// A field becomes a property, which brings two methods with it.
    fn take_field(&mut self, name: &str) -> bool {
        let accessors = ["get_", "set_"].map(|start| format!("{start}{name}"));
        !accessors
            .iter()
            .any(|accessor| self.method_names.contains(accessor))
            && self.take_name(name)
    }
}

struct PlannedMethod {
    name: String,
    signature: MethodSig,
}

struct Method {
    token: Token,
    name: String,
    signature: MethodSig,
}

impl<'a> Generator<'a> {
    pub(crate) fn define_members(&mut self, id: TypeId) {
        let token = self.types.token(id).expect("all types are defined");
        let ty = self.types.itself(id);
        if self.types.shape(id) == Shape::Enum {
            return self.define_enum_fields(id, token, &ty);
        }
        let mut scope = Scope::default();
        for nested in self.nested.get(&id).into_iter().flatten() {
            scope.names.insert(nested.clone());
        }

        let planned = self.plan_methods(id, &mut scope);
        let methods: Vec<Option<Method>> = (0..)
            .zip(planned)
            .map(|(index, planned)| {
                let planned = planned?;
                let token = self.define_method(id, token, &ty, index, &planned);
                Some(Method {
                    token,
                    name: planned.name,
                    signature: planned.signature,
                })
            })
            .collect();
        self.statistics.methods += methods.iter().flatten().count();
        self.define_properties(id, token, &mut scope, &methods);
        self.define_events(id, token, &ty, &mut scope, &methods);
        self.define_fields(id, token, &ty, &mut scope);

        match (self.types.shape(id), self.api.ty(id).kind) {
            (_, TypeKind::Delegate) => self.define_conversion(id, token, &ty),
            // `new X()` works for every struct in C#.
            (Shape::Class, TypeKind::Struct) => {
                let signature = MethodSig::new(true, Type::Void, vec![]);
                if scope.take_method(".ctor", &signature) {
                    self.define_empty_constructor(id, token, &ty, &signature);
                }
            }
            _ => {}
        }
    }

    /// Finds the C# signature and name of each method, or `None` for those C# cannot have.
    fn plan_methods(&mut self, id: TypeId, scope: &mut Scope) -> Vec<Option<PlannedMethod>> {
        let def = self.api.ty(id);
        let mut planned: Vec<Option<PlannedMethod>> = Vec::with_capacity(def.methods.len());
        for method in &def.methods {
            planned.push(match self.signature(id, method) {
                Ok(signature) => Some(PlannedMethod {
                    name: String::new(),
                    signature,
                }),
                Err(reason) => {
                    self.skip_method(id, method, reason);
                    None
                }
            });
        }
        // Names that can stay come first, so that a cleaned one never takes the name of another.
        for keep in [true, false] {
            for (method, planned) in def.methods.iter().zip(&mut planned) {
                let Some(plan) = planned else { continue };
                let original = self.api.text(method.name);
                if original == ".ctor" {
                    if keep && !scope.take_method(original, &plan.signature) {
                        *planned = None;
                        self.skip_method(id, method, Reason::SameConstructor);
                    } else {
                        plan.name = original.to_owned();
                    }
                    continue;
                }
                let clean = names::identifier(original);
                if (clean == original) == keep {
                    plan.name =
                        names::unique(clean, |name| scope.take_method(name, &plan.signature));
                }
            }
        }
        planned
    }

    fn skip_method(&mut self, id: TypeId, method: &MethodDef, reason: Reason) {
        let member = format!(
            "{}: {}",
            self.api.full_name(id),
            self.api.display_method(id, method)
        );
        self.skip(member, reason);
    }

    fn signature(&self, id: TypeId, method: &MethodDef) -> Result<MethodSig, Reason> {
        if self.api.ty(id).kind == TypeKind::Delegate && self.api.text(method.name) == ".ctor" {
            return Err(Reason::DelegateConstructor);
        }
        if method.params.len() > MAX_PARAMETERS {
            return Err(Reason::TooManyParameters);
        }
        let params = method
            .params
            .iter()
            .map(|param| self.types.parameter(param.ty))
            .collect::<Result<_, _>>()?;
        let ret = self.types.result(method.ret)?;
        let generic_count = method.generics.len() as u32;
        Ok(MethodSig {
            generic_count,
            ..MethodSig::new(!method.is_static(), ret, params)
        })
    }

    fn define_method(
        &mut self,
        id: TypeId,
        class: Token,
        ty: &Type,
        index: u32,
        planned: &PlannedMethod,
    ) -> Token {
        let api = self.api;
        let def = api.ty(id);
        let method = &def.methods[index as usize];
        let PlannedMethod { name, signature } = planned;
        let original = api.text(method.name);
        let is_struct = self.types.shape(id) == Shape::Struct;
        let is_constructor = original == ".ctor";

        // An object of an abstract class cannot be created, but its constructor can be patched.
        let is_abstract = def.kind == TypeKind::Class && def.flags & flags::TYPE_ABSTRACT != 0;
        let access = if is_constructor && is_abstract {
            method_flags::FAMILY
        } else {
            method_flags::PUBLIC
        };
        let mut method_flags = access | method_flags::HIDE_BY_SIG;
        if is_constructor {
            method_flags |= method_flags::CONSTRUCTOR;
        } else if name == original {
            // Marks accessors and operators.
            method_flags |= method.flags & method_flags::SPECIAL_NAME;
        }
        if method.is_static() {
            method_flags |= method_flags::STATIC;
        }
        // Text such as $"{position}" would otherwise only show the name of the struct.
        if is_struct
            && name == "ToString"
            && *signature == MethodSig::new(true, Type::String, vec![])
        {
            method_flags |= method_flags::VIRTUAL;
        }

        let token = self.define_with_parameters(class, name, method_flags, 0, method, signature);
        self.name_original(token, name, original);
        for generic in names::parameters(method.generics.iter().map(|&name| api.text(name))) {
            self.out.add_generic_param(token, &generic, 0);
        }

        let mut code = Code::new();
        if is_constructor && !is_struct {
            let base = self.wrapper_of(&self.types.base(id));
            self.interop
                .create_object(&mut self.out, &mut code, ty, base);
        }
        let with_object = !method.is_static() && !is_struct;
        let mut call = GameCall::begin(&mut self.out, &self.interop, code, ty, index, with_object);
        if is_struct && !method.is_static() {
            call.this(ty, is_constructor);
        }
        for generic in 0..signature.generic_count {
            call.type_argument(generic);
        }
        let first = u16::from(!method.is_static());
        for (argument, (param, ty)) in (first..).zip(method.params.iter().zip(&signature.params)) {
            match ty {
                Type::ByRef(target) => call.reference(target, argument, direction(param)),
                _ => call.value(ty, argument),
            }
        }
        call.finish(token, &signature.ret);
        token
    }

    /// Defines a method whose parameters have the names and directions they have in the game.
    fn define_with_parameters(
        &mut self,
        class: Token,
        name: &str,
        flags: u16,
        impl_flags: u16,
        method: &MethodDef,
        signature: &MethodSig,
    ) -> Token {
        let api = self.api;
        let names = names::parameters(method.params.iter().map(|param| api.text(param.name)));
        let params: Vec<ParamDefinition> = names
            .iter()
            .zip(&method.params)
            .zip(&signature.params)
            .map(|((name, param), ty)| ParamDefinition {
                name,
                flags: match (ty.unmodified(), direction(param)) {
                    (Type::ByRef(_), Direction::In) => flags::PARAM_IN,
                    (Type::ByRef(_), Direction::Out) => flags::PARAM_OUT,
                    _ => 0,
                },
            })
            .collect();
        let token = self.out.define_method(
            class,
            &MethodDefinition {
                name,
                flags,
                impl_flags,
                signature,
                params: &params,
            },
        );
        for (position, (definition, param)) in (0..).zip(params.iter().zip(&method.params)) {
            if definition.flags == flags::PARAM_IN {
                let target = self.out.param(token, position);
                self.out
                    .add_attribute(target, self.interop.is_read_only, &[], &[]);
            }
            let original = api.text(param.name);
            if !original.is_empty() && definition.name != original {
                let target = self.out.param(token, position);
                self.name_original(target, definition.name, original);
            }
        }
        token
    }

    fn define_empty_constructor(
        &mut self,
        id: TypeId,
        class: Token,
        ty: &Type,
        signature: &MethodSig,
    ) {
        let flags = method_flags::PUBLIC | method_flags::HIDE_BY_SIG | method_flags::CONSTRUCTOR;
        let definition = MethodDefinition {
            name: ".ctor",
            flags,
            impl_flags: 0,
            signature,
            params: &[],
        };
        let token = self.out.define_method(class, &definition);
        let base = self.wrapper_of(&self.types.base(id));
        let mut code = Code::new();
        self.interop
            .create_object(&mut self.out, &mut code, ty, base);
        code.ret();
        self.out.set_body(token, &code, &[]);
    }

    /// A delegate type no `Action` or `Func` fits, mostly because of `ref` parameters, gets a C#
    /// delegate `Handler` inside of it.
    pub(crate) fn define_handler(&mut self, id: TypeId) {
        const NESTED_PUBLIC_SEALED: u32 = 0x102;
        /// Code provided by the runtime.
        const RUNTIME: u16 = 3;
        let Some((invoke, mut signature)) = self.invoke(id) else {
            return;
        };
        if self
            .interop
            .callback(&mut self.out, &signature.params, &signature.ret)
            .is_some()
        {
            return;
        }
        let nested = self.nested.entry(id).or_default();
        let name = names::unique("Handler".to_owned(), |name| {
            !nested.iter().any(|taken| taken == name)
        });
        nested.push(name.clone());
        let handler = self.out.define_type(&TypeDefinition {
            name: &name,
            flags: NESTED_PUBLIC_SEALED,
            base: Some(self.interop.delegate_base),
            enclosing: self.types.token(id),
            ..Default::default()
        });
        for generic in names::parameters(
            self.api
                .ty(id)
                .generics
                .iter()
                .map(|&name| self.api.text(name)),
        ) {
            self.out.add_generic_param(handler, &generic, 0);
        }
        self.out.define_method(
            handler,
            &MethodDefinition {
                name: ".ctor",
                flags: method_flags::PUBLIC | method_flags::HIDE_BY_SIG | method_flags::CONSTRUCTOR,
                impl_flags: RUNTIME,
                signature: &MethodSig::new(true, Type::Void, vec![Type::Object, Type::IntPtr]),
                params: &[
                    ParamDefinition {
                        name: "object",
                        flags: 0,
                    },
                    ParamDefinition {
                        name: "method",
                        flags: 0,
                    },
                ],
            },
        );
        // C# insists on this mark for the `in` parameters of a delegate.
        for (ty, param) in signature.params.iter_mut().zip(&invoke.params) {
            if matches!(ty, Type::ByRef(_)) && direction(param) == Direction::In {
                let modifier = self.interop.in_modifier;
                *ty = Type::Modified {
                    required: true,
                    modifier,
                    ty: Box::new(ty.clone()),
                };
            }
        }
        let flags = method_flags::PUBLIC
            | method_flags::HIDE_BY_SIG
            | method_flags::VIRTUAL
            | method_flags::NEW_SLOT;
        self.define_with_parameters(handler, "Invoke", flags, RUNTIME, invoke, &signature);
        self.handlers.insert(id, handler);
    }

    fn invoke(&self, delegate: TypeId) -> Option<(&'a MethodDef, MethodSig)> {
        let invoke = self
            .api
            .ty(delegate)
            .methods
            .iter()
            .find(|method| self.api.text(method.name) == "Invoke")?;
        Some((invoke, self.signature(delegate, invoke).ok()?))
    }

    /// The C# delegate that converts to a delegate type of the game with these arguments.
    fn callback(&mut self, delegate: TypeId, arguments: &[Type]) -> Option<Type> {
        if let Some(&name) = self.handlers.get(&delegate) {
            return Some(match arguments {
                [] => Type::Class(name),
                _ => Type::Generic {
                    value_type: false,
                    name,
                    arguments: arguments.to_vec(),
                },
            });
        }
        let (_, signature) = self.invoke(delegate)?;
        let params: Vec<Type> = signature
            .params
            .iter()
            .map(|param| substitute(param, arguments))
            .collect();
        self.interop.callback(
            &mut self.out,
            &params,
            &substitute(&signature.ret, arguments),
        )
    }

    fn define_conversion(&mut self, id: TypeId, class: Token, ty: &Type) {
        let own = match ty {
            Type::Generic { arguments, .. } => arguments.as_slice(),
            _ => &[],
        };
        if let Some(callback) = self.callback(id, own) {
            self.interop
                .define_conversion(&mut self.out, class, ty, callback);
        }
    }

    fn define_properties(
        &mut self,
        id: TypeId,
        class: Token,
        scope: &mut Scope,
        methods: &[Option<Method>],
    ) {
        let api = self.api;
        let def = api.ty(id);
        let method = |index: Option<u32>| index.and_then(|index| methods[index as usize].as_ref());
        let mut default_member = None;
        for property in &def.properties {
            let (getter, setter) = (method(property.getter), method(property.setter));
            let signature = match (getter, setter) {
                (Some(Method { signature, .. }), _) => PropertySig {
                    has_this: signature.has_this,
                    ty: signature.ret.clone(),
                    params: signature.params.clone(),
                },
                (None, Some(Method { signature, .. })) => {
                    let mut params = signature.params.clone();
                    let Some(ty) = params.pop() else { continue };
                    PropertySig {
                        has_this: signature.has_this,
                        ty,
                        params,
                    }
                }
                // Its accessors have been counted as skipped.
                (None, None) => continue,
            };
            let original = api.text(property.name);
            let name = names::unique(names::identifier(original), |name| {
                if signature.params.is_empty() {
                    scope.take_name(name)
                } else {
                    scope.take_indexer(name, &signature.params)
                }
            });
            let accessors =
                [getter, setter].map(|accessor| accessor.map(|accessor| accessor.token));
            let token =
                self.out
                    .define_property(class, &name, &signature, accessors[0], accessors[1]);
            self.name_original(token, &name, original);
            self.statistics.properties += 1;
            if !signature.params.is_empty() && name == original {
                default_member.get_or_insert(name);
            }
        }
        // This is how C# finds the property behind `list[0]`.
        if let Some(name) = default_member {
            self.out.add_attribute(
                class,
                self.interop.default_member,
                &[Value::string(name)],
                &[],
            );
        }
    }

    /// C# only knows events of its own delegates, so an event gets a type such as `Action`. This is
    /// also why `+=` takes lambdas.
    fn define_events(
        &mut self,
        id: TypeId,
        class: Token,
        ty: &Type,
        scope: &mut Scope,
        methods: &[Option<Method>],
    ) {
        let api = self.api;
        let method = |index: Option<u32>| index.and_then(|index| methods[index as usize].as_ref());
        for event in &api.ty(id).events {
            let (Some(add), Some(remove)) = (method(event.add), method(event.remove)) else {
                continue;
            };
            let original = api.text(event.name);
            let Some(callback) = self.event_type(id, event.add) else {
                self.skip(
                    format!("{}: event {original}", api.full_name(id)),
                    Reason::EventDelegate,
                );
                continue;
            };
            let name = names::unique(names::identifier(original), |name| scope.take_name(name));
            let [add, remove] =
                [("subscribe", add), ("unsubscribe", remove)].map(|(verb, accessor)| {
                    self.define_event_accessor(
                        class,
                        ty,
                        &format!("{verb}_{name}"),
                        &callback,
                        scope,
                        accessor,
                    )
                });
            let callback = self.out.type_token(&callback);
            let token = self.out.define_event(class, &name, callback, add, remove);
            self.name_original(token, &name, original);
            self.statistics.events += 1;
        }
    }

    fn event_type(&mut self, id: TypeId, add: Option<u32>) -> Option<Type> {
        let [handler] = self.api.ty(id).methods[add? as usize].params.as_slice() else {
            return None;
        };
        let (delegate, arguments) = match self.api.sig(handler.ty) {
            TypeSig::Named(delegate) => (*delegate, &[][..]),
            TypeSig::Generic(delegate, arguments) => (*delegate, arguments.as_slice()),
            _ => return None,
        };
        let arguments: Vec<Type> = arguments
            .iter()
            .map(|&argument| self.types.value(argument))
            .collect::<Result<_, _>>()
            .ok()?;
        self.callback(delegate, &arguments)
    }

    /// `subscribe_X(Action handler) => add_X(Create<GameAction>(handler));`
    ///
    /// The name differs from the game's, or patches of `add_X` would find two methods.
    fn define_event_accessor(
        &mut self,
        class: Token,
        ty: &Type,
        name: &str,
        callback: &Type,
        scope: &mut Scope,
        accessor: &Method,
    ) -> Token {
        let has_this = accessor.signature.has_this;
        let own = MethodSig::new(has_this, Type::Void, vec![callback.clone()]);
        let name = names::unique(name.to_owned(), |name| scope.take_method(name, &own));
        let flags = method_flags::PUBLIC | method_flags::HIDE_BY_SIG | method_flags::SPECIAL_NAME;
        let definition = MethodDefinition {
            name: &name,
            flags: flags | if has_this { 0 } else { method_flags::STATIC },
            impl_flags: 0,
            signature: &own,
            params: &[ParamDefinition {
                name: "handler",
                flags: 0,
            }],
        };
        let token = self.out.define_method(class, &definition);
        let mut code = Code::new();
        if has_this {
            code.load_arg(0);
        }
        self.interop.create_delegate(
            &mut self.out,
            code.load_arg(has_this.into()),
            &accessor.signature.params[0],
        );
        // A generic type reaches even its own methods through its arguments.
        let target = match ty {
            Type::Generic { .. } => {
                let class = self.out.type_token(ty);
                self.out
                    .method_ref(class, &accessor.name, accessor.signature.clone())
            }
            _ => accessor.token,
        };
        code.call(Opcode::Call, target, 1 + u16::from(has_this), false)
            .ret();
        self.out.set_body(token, &code, &[]);
        token
    }

    fn define_enum_fields(&mut self, id: TypeId, class: Token, ty: &Type) {
        let value = self.types.enum_value(id);
        let flags = field_flags::PUBLIC | field_flags::ENUM_VALUE;
        self.out.define_field(class, "value__", flags, &value);
        let mut scope = Scope::default();
        for field in self
            .api
            .ty(id)
            .fields
            .iter()
            .filter(|field| field.is_literal())
        {
            self.define_literal(id, class, ty.clone(), field, &mut scope);
        }
    }

    fn define_fields(&mut self, id: TypeId, class: Token, ty: &Type, scope: &mut Scope) {
        let api = self.api;
        let def = api.ty(id);
        let is_struct = self.types.shape(id) == Shape::Struct;
        let properties: HashSet<&str> = def
            .properties
            .iter()
            .map(|property| api.text(property.name))
            .collect();
        for (index, field) in (0..).zip(&def.fields) {
            let original = api.text(field.name);
            let property = original
                .strip_prefix('<')
                .and_then(|name| name.strip_suffix(">k__BackingField"));
            let is_bytes = is_struct && !field.is_static();
            if !is_bytes && property.is_some_and(|name| properties.contains(name)) {
                continue;
            }
            let field_type = match self.types.value(field.ty) {
                Ok(field_type) => field_type,
                Err(reason) => {
                    self.skip_field(id, field, reason);
                    continue;
                }
            };
            if field.is_literal() {
                self.define_literal(id, class, field_type, field, scope);
            } else if is_bytes {
                let name = names::unique(names::identifier(original), |name| scope.take_name(name));
                let token = self
                    .out
                    .define_field(class, &name, field_flags::PUBLIC, &field_type);
                self.out.set_field_offset(token, field.offset as u32);
                self.name_original(token, &name, original);
                self.statistics.fields += 1;
            } else {
                let name =
                    names::unique(names::identifier(original), |name| scope.take_field(name));
                let property =
                    self.define_field_property(class, ty, index, field, &name, &field_type);
                self.name_original(property, &name, original);
                self.statistics.fields += 1;
            }
        }
    }

    fn skip_field(&mut self, id: TypeId, field: &FieldDef, reason: Reason) {
        let ty = self.api.display_sig(field.ty, Some(id), None);
        let member = format!(
            "{}: {ty} {}",
            self.api.full_name(id),
            self.api.text(field.name)
        );
        self.skip(member, reason);
    }

    fn define_literal(
        &mut self,
        id: TypeId,
        class: Token,
        ty: Type,
        field: &FieldDef,
        scope: &mut Scope,
    ) {
        let constant = self
            .types
            .constant_type(field.ty)
            .zip(field.constant.as_ref())
            .and_then(|(ty, value)| constant(&ty, value, |text| self.api.text(text)));
        let Some(constant) = constant else {
            return self.skip_field(id, field, Reason::Constant);
        };
        let original = self.api.text(field.name);
        let name = names::unique(names::identifier(original), |name| scope.take_name(name));
        let flags = field_flags::PUBLIC
            | field_flags::STATIC
            | field_flags::LITERAL
            | field_flags::HAS_DEFAULT;
        let token = self.out.define_field(class, &name, flags, &ty);
        self.out.set_constant(token, &constant);
        self.name_original(token, &name, original);
        self.statistics.fields += 1;
    }

    fn define_field_property(
        &mut self,
        class: Token,
        ty: &Type,
        index: u32,
        field: &FieldDef,
        name: &str,
        field_type: &Type,
    ) -> Token {
        let is_static = field.is_static();
        let [getter, setter] = [false, true].map(|writes| {
            let (start, ret, params) = if writes {
                ("set_", Type::Void, vec![field_type.clone()])
            } else {
                ("get_", field_type.clone(), vec![])
            };
            let flags =
                method_flags::PUBLIC | method_flags::HIDE_BY_SIG | method_flags::SPECIAL_NAME;
            let accessor = self.out.define_method(
                class,
                &MethodDefinition {
                    name: &format!("{start}{name}"),
                    flags: flags | if is_static { method_flags::STATIC } else { 0 },
                    impl_flags: 0,
                    signature: &MethodSig::new(!is_static, ret, params),
                    params: if writes {
                        &[ParamDefinition {
                            name: "value",
                            flags: 0,
                        }]
                    } else {
                        &[]
                    },
                },
            );
            let code =
                self.interop
                    .field_access(&mut self.out, ty, field_type, index, is_static, writes);
            self.out.set_body(accessor, &code, &[]);
            accessor
        });
        let signature = PropertySig {
            has_this: !is_static,
            ty: field_type.clone(),
            params: vec![],
        };
        self.out
            .define_property(class, name, &signature, Some(getter), Some(setter))
    }
}

fn direction(param: &gameapi::Param) -> Direction {
    match param.flags & (flags::PARAM_IN | flags::PARAM_OUT) {
        flags::PARAM_IN => Direction::In,
        flags::PARAM_OUT => Direction::Out,
        _ => Direction::Both,
    }
}

/// The value as a constant of the given type, or `None` if that type cannot hold it.
fn constant<'a>(
    ty: &Type,
    value: &gameapi::Constant,
    text: impl Fn(u32) -> &'a str,
) -> Option<Constant> {
    use gameapi::Constant as Value;
    Some(match (ty, value) {
        (Type::Bool, Value::UInt(value)) => Constant::Bool(*value != 0),
        (Type::Char, Value::UInt(value)) => Constant::Char(u16::try_from(*value).ok()?),
        (Type::I8, Value::Int(value)) => Constant::I8(i8::try_from(*value).ok()?),
        (Type::U8, Value::UInt(value)) => Constant::U8(u8::try_from(*value).ok()?),
        (Type::I16, Value::Int(value)) => Constant::I16(i16::try_from(*value).ok()?),
        (Type::U16, Value::UInt(value)) => Constant::U16(u16::try_from(*value).ok()?),
        (Type::I32, Value::Int(value)) => Constant::I32(i32::try_from(*value).ok()?),
        (Type::U32, Value::UInt(value)) => Constant::U32(u32::try_from(*value).ok()?),
        (Type::I64, Value::Int(value)) => Constant::I64(*value),
        (Type::U64, Value::UInt(value)) => Constant::U64(*value),
        (Type::F32, Value::Float(value)) => Constant::F32(*value as f32),
        (Type::F64, Value::Float(value)) => Constant::F64(*value),
        (Type::String, Value::Text(value)) => Constant::String(text(*value).to_owned()),
        (
            Type::String
            | Type::Class(_)
            | Type::Generic {
                value_type: false, ..
            },
            Value::Null,
        ) => Constant::Null,
        _ => return None,
    })
}
