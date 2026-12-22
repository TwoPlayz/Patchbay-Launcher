//! References to `Patchbay.dll` and .NET, and the few shapes of code generated members consist of.
//!
//! Every member is found by the exact signature it has in `managed/Patchbay/Interop`. A change
//! there shows when the runtime compiles the generated code, which `tests/dotnet.rs` does.

use crate::types::Known;
use patchbay_clr::{
    AssemblyBuilder, Code, MethodDefinition, MethodSig, Opcode, ParamDefinition, Token, Type,
};

/// The most parameters `GameCall` can pass.
pub const MAX_PARAMETERS: usize = 32;

/// ECMA-335 `MethodAttributes`.
pub mod method_flags {
    pub const FAMILY: u16 = 4;
    pub const PUBLIC: u16 = 6;
    pub const STATIC: u16 = 0x10;
    pub const VIRTUAL: u16 = 0x40;
    pub const HIDE_BY_SIG: u16 = 0x80;
    pub const NEW_SLOT: u16 = 0x100;
    pub const SPECIAL_NAME: u16 = 0x800;
    /// `SPECIAL_NAME` and `RT_SPECIAL_NAME`.
    pub const CONSTRUCTOR: u16 = 0x1800;
}

pub struct Interop {
    // Types.
    system: Token,
    object: Type,
    structure: Type,
    delegate: Type,
    array: Token,
    nullable: Token,
    pointer: Type,
    call: Type,
    slot: Token,
    pub enum_base: Token,
    pub value_base: Token,
    pub delegate_base: Token,
    pub in_modifier: Token,
    // Constructors of attributes.
    pub game_type: Token,
    pub original_name: Token,
    pub game_build: Token,
    pub default_member: Token,
    pub is_read_only: Token,
    // Methods.
    begin: Token,
    this: Token,
    type_argument: Token,
    argument: Token,
    reference: Token,
    invoke: Token,
    result: Token,
    new_object: Token,
    create_delegate: Token,
    get: Token,
    set: Token,
    get_static: Token,
    set_static: Token,
}

impl Interop {
    pub fn new(out: &mut AssemblyBuilder) -> Self {
        const MICROSOFT_KEY: [u8; 8] = [0xb0, 0x3f, 0x5f, 0x7f, 0x11, 0xd5, 0x0a, 0x3a];
        let system = out.assembly_ref("System.Runtime", [10, 0, 0, 0], &MICROSOFT_KEY);
        let version = [
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR"),
            env!("CARGO_PKG_VERSION_PATCH"),
        ];
        let [major, minor, patch] =
            version.map(|part| part.parse().expect("Cargo checks the version"));
        let patchbay = out.assembly_ref("Patchbay", [major, minor, patch, 0], &[]);

        let mut ours = |name| out.type_ref(patchbay, "Patchbay.Interop", name);
        let object = Type::Class(ours("Il2CppObject"));
        let structure = Type::Class(ours("Il2CppStruct"));
        let delegate_class = ours("Il2CppDelegate");
        let array = ours("Il2CppArray`1");
        let pointer = Type::Value(ours("ObjectPointer"));
        let game_call = ours("GameCall");
        let slot = ours("RefSlot`1");
        let game_objects = ours("GameObjects");
        let game_field = ours("GameField");
        let game_type = ours("GameTypeAttribute");
        let original_name = ours("OriginalNameAttribute");
        let game_build = ours("GameBuildAttribute");
        let default_member = out.type_ref(system, "System.Reflection", "DefaultMemberAttribute");
        let is_read_only = out.type_ref(
            system,
            "System.Runtime.CompilerServices",
            "IsReadOnlyAttribute",
        );
        let system_delegate = Type::Class(out.type_ref(system, "System", "Delegate"));

        let mut constructor = |attribute, params| {
            out.method_ref(attribute, ".ctor", MethodSig::new(true, Type::Void, params))
        };
        let game_type = constructor(game_type, vec![Type::I32, Type::I32]);
        let original_name = constructor(original_name, vec![Type::String]);
        let game_build = constructor(game_build, vec![Type::String, Type::String]);
        let default_member = constructor(default_member, vec![Type::String]);
        let is_read_only = constructor(is_read_only, vec![]);

        let own = || Type::MethodParam(0);
        let mut on_call = |name, generic_count, ret, params| {
            let signature = MethodSig {
                generic_count,
                ..MethodSig::new(true, ret, params)
            };
            out.method_ref(game_call, name, signature)
        };
        let any_slot = Type::Generic {
            value_type: true,
            name: slot,
            arguments: vec![own()],
        };
        let begin = on_call("Begin", 1, Type::Void, vec![Type::I32, object.clone()]);
        let this = on_call("Self", 1, Type::Void, vec![Type::by_ref(any_slot.clone())]);
        let type_argument = on_call("TypeArg", 1, Type::Void, vec![]);
        let argument = on_call("Arg", 1, Type::Void, vec![Type::by_ref(own())]);
        let reference = on_call("Ref", 1, Type::Void, vec![Type::by_ref(any_slot)]);
        let invoke = on_call("Invoke", 0, Type::Void, vec![]);
        let result = on_call("Result", 1, own(), vec![]);

        let mut on_class = |class, name, generic_count, ret, params| {
            let signature = MethodSig {
                generic_count,
                ..MethodSig::new(false, ret, params)
            };
            out.method_ref(class, name, signature)
        };
        let new_object = on_class(game_objects, "New", 1, pointer.clone(), vec![]);
        let create_delegate = on_class(delegate_class, "Create", 1, own(), vec![system_delegate]);
        let value = || Type::MethodParam(1);
        let get = on_class(
            game_field,
            "Get",
            2,
            value(),
            vec![object.clone(), Type::I32],
        );
        let set = on_class(
            game_field,
            "Set",
            2,
            Type::Void,
            vec![object.clone(), Type::I32, value()],
        );
        let get_static = on_class(game_field, "GetStatic", 2, value(), vec![Type::I32]);
        let set_static = on_class(
            game_field,
            "SetStatic",
            2,
            Type::Void,
            vec![Type::I32, value()],
        );

        Self {
            system,
            object,
            structure,
            delegate: Type::Class(delegate_class),
            array,
            nullable: out.type_ref(system, "System", "Nullable`1"),
            pointer,
            call: Type::Value(game_call),
            slot,
            enum_base: out.type_ref(system, "System", "Enum"),
            value_base: out.type_ref(system, "System", "ValueType"),
            delegate_base: out.type_ref(system, "System", "MulticastDelegate"),
            in_modifier: out.type_ref(system, "System.Runtime.InteropServices", "InAttribute"),
            game_type,
            original_name,
            game_build,
            default_member,
            is_read_only,
            begin,
            this,
            type_argument,
            argument,
            reference,
            invoke,
            result,
            new_object,
            create_delegate,
            get,
            set,
            get_static,
            set_static,
        }
    }

    pub fn known(&self) -> Known {
        Known {
            object: self.object.clone(),
            structure: self.structure.clone(),
            delegate: self.delegate.clone(),
            array: self.array,
            nullable: self.nullable,
        }
    }

    fn wrapper_signature(&self) -> MethodSig {
        MethodSig::new(true, Type::Void, vec![self.pointer.clone()])
    }

    /// The constructor for existing objects, still without code.
    pub fn define_wrapper(&self, out: &mut AssemblyBuilder, class: Token) -> Token {
        out.define_method(
            class,
            &MethodDefinition {
                name: ".ctor",
                flags: method_flags::PUBLIC | method_flags::HIDE_BY_SIG | method_flags::CONSTRUCTOR,
                impl_flags: 0,
                signature: &self.wrapper_signature(),
                params: &[ParamDefinition {
                    name: "pointer",
                    flags: 0,
                }],
            },
        )
    }

    /// The same constructor of a class that is generic or not ours.
    pub fn wrapper_ref(&self, out: &mut AssemblyBuilder, class: Token) -> Token {
        out.method_ref(class, ".ctor", self.wrapper_signature())
    }

    /// `X(ObjectPointer pointer) : base(pointer) { }`
    pub fn write_wrapper(&self, out: &mut AssemblyBuilder, wrapper: Token, base: Token) {
        let mut code = Code::new();
        code.load_arg(0)
            .load_arg(1)
            .call(Opcode::Call, base, 2, false)
            .ret();
        out.set_body(wrapper, &code, &[]);
    }

    /// `base(GameObjects.New<X>())`, where `base` is the constructor for existing objects.
    pub fn create_object(
        &self,
        out: &mut AssemblyBuilder,
        code: &mut Code,
        class: &Type,
        base: Token,
    ) {
        let new_object = out.method_spec(self.new_object, std::slice::from_ref(class));
        code.load_arg(0)
            .call(Opcode::Call, new_object, 0, true)
            .call(Opcode::Call, base, 2, false);
    }

    /// Code of an accessor of a property that stands for a field.
    pub fn field_access(
        &self,
        out: &mut AssemblyBuilder,
        class: &Type,
        ty: &Type,
        index: u32,
        is_static: bool,
        writes: bool,
    ) -> Code {
        let method = match (is_static, writes) {
            (false, false) => self.get,
            (false, true) => self.set,
            (true, false) => self.get_static,
            (true, true) => self.set_static,
        };
        let method = out.method_spec(method, &[class.clone(), ty.clone()]);
        let object = u16::from(!is_static);
        let mut code = Code::new();
        if !is_static {
            code.load_arg(0);
        }
        code.load_i32(index as i32);
        if writes {
            code.load_arg(object);
        }
        code.call(
            Opcode::Call,
            method,
            object + 1 + u16::from(writes),
            !writes,
        )
        .ret();
        code
    }

    /// `Action<...>` or `Func<...>` with these parameters, if .NET has it.
    pub fn callback(&self, out: &mut AssemblyBuilder, params: &[Type], ret: &Type) -> Option<Type> {
        const MOST_PARAMETERS: usize = 16;
        let mut all = params.iter().chain([ret]);
        if params.len() > MOST_PARAMETERS || all.any(|ty| matches!(ty, Type::ByRef(_))) {
            return None;
        }
        let mut arguments = params.to_vec();
        let mut name = "Action";
        if *ret != Type::Void {
            name = "Func";
            arguments.push(ret.clone());
        }
        if arguments.is_empty() {
            return Some(Type::Class(out.type_ref(self.system, "System", name)));
        }
        let name = out.type_ref(
            self.system,
            "System",
            &format!("{name}`{}", arguments.len()),
        );
        Some(Type::Generic {
            value_type: false,
            name,
            arguments,
        })
    }

    /// `Create<X>(handler)`, with the handler on the stack.
    pub fn create_delegate(&self, out: &mut AssemblyBuilder, code: &mut Code, ty: &Type) {
        let create = out.method_spec(self.create_delegate, std::slice::from_ref(ty));
        code.call(Opcode::Call, create, 1, true);
    }

    /// `static implicit operator X(Action handler) => Create<X>(handler);`
    pub fn define_conversion(
        &self,
        out: &mut AssemblyBuilder,
        class: Token,
        ty: &Type,
        callback: Type,
    ) {
        let operator = out.define_method(
            class,
            &MethodDefinition {
                name: "op_Implicit",
                flags: method_flags::PUBLIC
                    | method_flags::STATIC
                    | method_flags::HIDE_BY_SIG
                    | method_flags::SPECIAL_NAME,
                impl_flags: 0,
                signature: &MethodSig::new(false, ty.clone(), vec![callback]),
                params: &[ParamDefinition {
                    name: "handler",
                    flags: 0,
                }],
            },
        );
        let mut code = Code::new();
        self.create_delegate(out, code.load_arg(0), ty);
        code.ret();
        out.set_body(operator, &code, &[]);
    }

    fn slot_of(&self, ty: &Type) -> Type {
        Type::Generic {
            value_type: true,
            name: self.slot,
            arguments: vec![ty.clone()],
        }
    }
}

/// Code that calls a method of the game, in the order `Patchbay.Interop.GameCall` wants it.
pub struct GameCall<'a> {
    out: &'a mut AssemblyBuilder,
    interop: &'a Interop,
    code: Code,
    locals: Vec<Type>,
    /// Slots to copy back after the call: the C# argument and the local variable.
    changed: Vec<(u16, u16)>,
}

impl<'a> GameCall<'a> {
    /// `code` is what runs before the call. `with_object` passes `this`, which has to be a class.
    pub fn begin(
        out: &'a mut AssemblyBuilder,
        interop: &'a Interop,
        mut code: Code,
        class: &Type,
        index: u32,
        with_object: bool,
    ) -> Self {
        let begin = out.method_spec(interop.begin, std::slice::from_ref(class));
        code.load_local_address(0).load_i32(index as i32);
        if with_object {
            code.load_arg(0);
        } else {
            code.op(Opcode::Ldnull);
        }
        code.call(Opcode::Call, begin, 3, false);
        Self {
            out,
            interop,
            code,
            locals: vec![interop.call.clone()],
            changed: Vec::new(),
        }
    }

    /// Passes `this` of a C# struct, which the method may change. A constructor gets an empty one.
    pub fn this(&mut self, ty: &Type, is_constructor: bool) {
        let method = self.interop.this;
        self.pass_slot(method, ty, 0, !is_constructor, true);
    }

    pub fn type_argument(&mut self, index: u32) {
        let method = self
            .out
            .method_spec(self.interop.type_argument, &[Type::MethodParam(index)]);
        self.code
            .load_local_address(0)
            .call(Opcode::Call, method, 1, false);
    }

    pub fn value(&mut self, ty: &Type, argument: u16) {
        let method = self
            .out
            .method_spec(self.interop.argument, std::slice::from_ref(ty));
        self.code
            .load_local_address(0)
            .load_arg_address(argument)
            .call(Opcode::Call, method, 2, false);
    }

    pub fn reference(&mut self, ty: &Type, argument: u16, direction: Direction) {
        if direction == Direction::Out {
            let ty = self.out.type_token(ty);
            self.code.load_arg(argument).token(Opcode::Initobj, ty);
        }
        self.pass_slot(
            self.interop.reference,
            ty,
            argument,
            true,
            direction != Direction::In,
        );
    }

    fn pass_slot(&mut self, method: Token, ty: &Type, argument: u16, loads: bool, stores: bool) {
        let local = self.locals.len() as u16;
        self.locals.push(self.interop.slot_of(ty));
        if loads {
            self.move_slot("Load", local, argument);
        }
        let method = self.out.method_spec(method, std::slice::from_ref(ty));
        self.code
            .load_local_address(0)
            .load_local_address(local)
            .call(Opcode::Call, method, 2, false);
        if stores {
            self.changed.push((argument, local));
        }
    }

    /// `slot.Load(ref argument)` or `slot.Store(ref argument)`
    fn move_slot(&mut self, method: &str, local: u16, argument: u16) {
        let slot = self.out.type_token(&self.locals[usize::from(local)]);
        let signature = MethodSig::new(true, Type::Void, vec![Type::by_ref(Type::TypeParam(0))]);
        let method = self.out.method_ref(slot, method, signature);
        self.code
            .load_local_address(local)
            .load_arg(argument)
            .call(Opcode::Call, method, 2, false);
    }

    /// Writes the whole code into `method`.
    pub fn finish(mut self, method: Token, ret: &Type) {
        self.code
            .load_local_address(0)
            .call(Opcode::Call, self.interop.invoke, 1, false);
        for (argument, local) in std::mem::take(&mut self.changed) {
            self.move_slot("Store", local, argument);
        }
        if *ret != Type::Void {
            // A reference arrives as an address, which is all a `ref` result needs to be.
            let ret = if let Type::ByRef(_) = ret {
                &Type::IntPtr
            } else {
                ret
            };
            let result = self
                .out
                .method_spec(self.interop.result, std::slice::from_ref(ret));
            self.code
                .load_local_address(0)
                .call(Opcode::Call, result, 1, true);
        }
        self.code.ret();
        self.out.set_body(method, &self.code, &self.locals);
    }
}

/// How a `ref` parameter is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    In,
    Out,
    Both,
}
