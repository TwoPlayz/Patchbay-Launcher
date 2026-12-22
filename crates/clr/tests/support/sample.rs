//! Assemblies in the style of the generated game bindings. `dotnet/Consumer` uses the small one.

use patchbay_clr::*;

pub const PUBLIC: u32 = 0x1;
pub const NESTED_PUBLIC: u32 = 0x2;
pub const EXPLICIT_LAYOUT: u32 = 0x10;
pub const INTERFACE: u32 = 0x20;
pub const ABSTRACT: u32 = 0x80;
pub const SEALED: u32 = 0x100;
const CONSTRUCTOR: u16 = 0x1886;
const METHOD: u16 = 0x86;
const STATIC: u16 = 0x10;
const SPECIAL: u16 = 0x800;
const FIELD: u16 = 0x6;
const LITERAL: u16 = 0x8056;

/// The builder with everything the bindings refer to.
struct Bindings {
    builder: AssemblyBuilder,
    runtime: Token,
    interop: Token,
    object: Token,
    game_call: Token,
    pointer: Type,
    constructor: Token,
    game_type: Token,
}

fn method(has_this: bool, ret: Type, params: Vec<Type>) -> MethodSig {
    MethodSig::new(has_this, ret, params)
}

fn generic(count: u32, signature: MethodSig) -> MethodSig {
    MethodSig {
        generic_count: count,
        ..signature
    }
}

fn int(value: i32) -> Value {
    Value::Constant(Constant::I32(value))
}

impl Bindings {
    fn new(name: &str) -> Self {
        let mut builder = AssemblyBuilder::new(name, [1, 2, 3, 4]);
        let runtime = builder.assembly_ref(
            "System.Runtime",
            [10, 0, 0, 0],
            &[0xb0, 0x3f, 0x5f, 0x7f, 0x11, 0xd5, 0x0a, 0x3a],
        );
        let interop = builder.assembly_ref("Interop", [1, 0, 0, 0], &[]);
        let ns = "Patchbay.Interop";
        let object = builder.type_ref(interop, ns, "Il2CppObject");
        let game_call = builder.type_ref(interop, ns, "GameCall");
        let pointer = Type::Value(builder.type_ref(interop, ns, "ObjectPointer"));
        let constructor = builder.method_ref(
            object,
            ".ctor",
            method(true, Type::Void, vec![pointer.clone()]),
        );
        let game_type = builder.type_ref(interop, ns, "GameTypeAttribute");
        let game_type = builder.method_ref(
            game_type,
            ".ctor",
            method(true, Type::Void, vec![Type::I32, Type::I32]),
        );

        let build = builder.type_ref(interop, ns, "GameBuildAttribute");
        let build = builder.method_ref(
            build,
            ".ctor",
            method(true, Type::Void, vec![Type::String, Type::String]),
        );
        builder.add_attribute(
            Token::ASSEMBLY,
            build,
            &[Value::string("a".repeat(64)), Value::string("b".repeat(64))],
            &[],
        );
        let framework = builder.type_ref(
            runtime,
            "System.Runtime.Versioning",
            "TargetFrameworkAttribute",
        );
        let framework = builder.method_ref(
            framework,
            ".ctor",
            method(true, Type::Void, vec![Type::String]),
        );
        builder.add_attribute(
            Token::ASSEMBLY,
            framework,
            &[Value::string(".NETCoreApp,Version=v10.0")],
            &[NamedValue {
                name: "FrameworkDisplayName".into(),
                is_field: false,
                value: Value::string(".NET 10.0"),
            }],
        );
        Self {
            builder,
            runtime,
            interop,
            object,
            game_call,
            pointer,
            constructor,
            game_type,
        }
    }

    fn system(&mut self, name: &str) -> Token {
        self.builder.type_ref(self.runtime, "System", name)
    }

    fn interop(&mut self, name: &str) -> Token {
        self.builder
            .type_ref(self.interop, "Patchbay.Interop", name)
    }

    fn class(&mut self, name: &str, enclosing: Option<Token>, index: i32) -> Token {
        let ty = self.builder.define_type(&TypeDefinition {
            namespace: if enclosing.is_some() { "" } else { "Game" },
            name,
            flags: if enclosing.is_some() {
                NESTED_PUBLIC
            } else {
                PUBLIC
            },
            base: Some(self.object),
            enclosing,
        });
        self.builder
            .add_attribute(ty, self.game_type, &[int(1), int(index)], &[]);
        ty
    }

    /// `X(ObjectPointer pointer) : base(pointer) { }`
    fn constructor(&mut self, ty: Token, base: Token) -> Token {
        let signature = method(true, Type::Void, vec![self.pointer.clone()]);
        let token = self.builder.define_method(
            ty,
            &MethodDefinition {
                name: ".ctor",
                flags: CONSTRUCTOR,
                impl_flags: 0,
                signature: &signature,
                params: &[ParamDefinition {
                    name: "pointer",
                    flags: 0,
                }],
            },
        );
        let mut code = Code::new();
        code.load_arg(0)
            .load_arg(1)
            .call(Opcode::Call, base, 2, false)
            .ret();
        self.builder.set_body(token, &code, &[]);
        token
    }

    /// Calls a method of `GameCall`, whose address and arguments are on the stack.
    fn game_call(
        &mut self,
        code: &mut Code,
        name: &str,
        signature: MethodSig,
        argument: Option<&Type>,
    ) {
        let pops = signature.params.len() as u16 + 1;
        let pushes = signature.ret != Type::Void;
        let mut token = self.builder.method_ref(self.game_call, name, signature);
        if let Some(argument) = argument {
            token = self
                .builder
                .method_spec(token, std::slice::from_ref(argument));
        }
        code.call(Opcode::Call, token, pops, pushes);
    }

    /// A method as `docs/ARCHITECTURE.md` describes it: begin, arguments, invoke, result.
    fn forward(
        &mut self,
        ty: Token,
        owner: &Type,
        index: i32,
        definition: &MethodDefinition,
    ) -> Token {
        let signature = definition.signature;
        let token = self.builder.define_method(ty, definition);
        let mut locals = vec![Type::Value(self.game_call)];
        let mut code = Code::new();
        code.load_local_address(0).load_i32(index);
        if signature.has_this {
            code.load_arg(0);
        } else {
            code.op(Opcode::Ldnull);
        }
        let begin = generic(
            1,
            method(true, Type::Void, vec![Type::I32, Type::Class(self.object)]),
        );
        self.game_call(&mut code, "Begin", begin, Some(owner));
        let slot_type = self.interop("RefSlot`1");
        let slot = |argument: Type| Type::Generic {
            value_type: true,
            name: slot_type,
            arguments: vec![argument],
        };
        let by_ref_param = || Type::by_ref(Type::TypeParam(0));
        let mut slots = Vec::new();
        for (index, param) in (u16::from(signature.has_this)..).zip(&signature.params) {
            match param.unmodified() {
                Type::ByRef(target) => {
                    let local = locals.len() as u16;
                    let slot_type = slot((**target).clone());
                    locals.push(slot_type.clone());
                    let parent = self.builder.type_token(&slot_type);
                    let load = method(true, Type::Void, vec![by_ref_param()]);
                    let load = self.builder.method_ref(parent, "Load", load);
                    code.load_local_address(local).load_arg(index).call(
                        Opcode::Call,
                        load,
                        2,
                        false,
                    );
                    code.load_local_address(0).load_local_address(local);
                    let pass = method(
                        true,
                        Type::Void,
                        vec![Type::by_ref(slot(Type::MethodParam(0)))],
                    );
                    self.game_call(&mut code, "Ref", generic(1, pass), Some(target));
                    slots.push((parent, local, index));
                }
                plain => {
                    code.load_local_address(0).load_arg_address(index);
                    let arg = method(true, Type::Void, vec![Type::by_ref(Type::MethodParam(0))]);
                    self.game_call(&mut code, "Arg", generic(1, arg), Some(plain));
                }
            }
        }
        code.load_local_address(0);
        self.game_call(&mut code, "Invoke", method(true, Type::Void, vec![]), None);
        for (parent, local, index) in slots {
            let store = method(true, Type::Void, vec![by_ref_param()]);
            let store = self.builder.method_ref(parent, "Store", store);
            code.load_local_address(local)
                .load_arg(index)
                .call(Opcode::Call, store, 2, false);
        }
        if signature.ret != Type::Void {
            code.load_local_address(0);
            let result = generic(1, method(true, Type::MethodParam(0), vec![]));
            self.game_call(&mut code, "Result", result, Some(&signature.ret));
        }
        code.ret();
        self.builder.set_body(token, &code, &locals);
        token
    }
}

/// Uses every feature of the writer once.
pub fn small() -> Vec<u8> {
    let mut b = Bindings::new("Sample");
    let base = b.constructor;

    // Members are added in another order than the types, so their rows have to move.
    let player = b.class("Player", None, 7);
    let state = {
        let base = b.system("Enum");
        b.builder.define_type(&TypeDefinition {
            namespace: "",
            name: "State",
            flags: NESTED_PUBLIC | SEALED,
            base: Some(base),
            enclosing: Some(player),
        })
    };
    let vector = {
        let base = b.system("ValueType");
        b.builder.define_type(&TypeDefinition {
            namespace: "Game",
            name: "Vector",
            flags: PUBLIC | EXPLICIT_LAYOUT | SEALED,
            base: Some(base),
            enclosing: None,
        })
    };
    b.builder.set_layout(vector, 0, 16);
    let boss = b.class("Boss", None, 9);
    b.builder.set_base(boss, player);

    let boss_constructor = {
        // Refers to a constructor that is only defined further down.
        let signature = method(true, Type::Void, vec![b.pointer.clone()]);
        let base = b.builder.method_ref(player, ".ctor", signature);
        b.constructor(boss, base)
    };
    let _ = boss_constructor;

    b.builder.define_field(state, "value__", 0x606, &Type::U8);
    for (name, value) in [("Idle", 0), ("Playing", 1), ("Dead", 200)] {
        let field = b
            .builder
            .define_field(state, name, LITERAL, &Type::Value(state));
        b.builder.set_constant(field, &Constant::U8(value));
    }
    for (index, name) in ["x", "y", "z"].into_iter().enumerate() {
        let field = b.builder.define_field(vector, name, FIELD, &Type::F32);
        b.builder.set_field_offset(field, 4 * index as u32);
    }
    let overlap = b.builder.define_field(vector, "bits", FIELD, &Type::U32);
    b.builder.set_field_offset(overlap, 0);

    let constants = [
        ("Bool", Type::Bool, Constant::Bool(true)),
        ("Char", Type::Char, Constant::Char(0x20ac)),
        ("SByte", Type::I8, Constant::I8(-5)),
        ("Short", Type::I16, Constant::I16(-300)),
        ("UShort", Type::U16, Constant::U16(65000)),
        ("Int", Type::I32, Constant::I32(i32::MIN)),
        ("UInt", Type::U32, Constant::U32(u32::MAX)),
        ("Long", Type::I64, Constant::I64(i64::MIN)),
        ("ULong", Type::U64, Constant::U64(u64::MAX)),
        ("Float", Type::F32, Constant::F32(1.5)),
        ("Double", Type::F64, Constant::F64(-2.25)),
        (
            "Text",
            Type::String,
            Constant::String("h\u{e9}llo \u{1f3b8}".into()),
        ),
        ("Nothing", Type::String, Constant::Null),
    ];
    for (name, ty, value) in &constants {
        let field = b.builder.define_field(player, name, LITERAL, ty);
        b.builder.set_constant(field, value);
    }
    let counter = b
        .builder
        .define_field(player, "Counter", FIELD | STATIC, &Type::I32);
    b.constructor(player, base);

    let owner = Type::Class(player);
    forwarding_methods(&mut b, player, &owner, state, vector);
    property_and_event(&mut b, player);
    plain_code(&mut b, player, counter);
    generic_type(&mut b);
    delegate(&mut b);
    interface(&mut b);
    b.builder.finish().unwrap()
}

fn forwarding_methods(b: &mut Bindings, player: Token, owner: &Type, state: Token, vector: Token) {
    let named = |name: &'static str| ParamDefinition { name, flags: 0 };
    // int Move(string, ref Vector)
    let signature = method(
        true,
        Type::I32,
        vec![Type::String, Type::by_ref(Type::Value(vector))],
    );
    b.forward(
        player,
        owner,
        0,
        &MethodDefinition {
            name: "Move",
            flags: METHOD,
            impl_flags: 0,
            signature: &signature,
            params: &[named("where"), named("position")],
        },
    );
    // void Reset(), an overload of Reset(State, long)
    let signature = method(true, Type::Void, vec![]);
    let definition = MethodDefinition {
        name: "Reset",
        flags: METHOD,
        impl_flags: 0,
        signature: &signature,
        params: &[],
    };
    b.forward(player, owner, 1, &definition);
    let signature = method(
        true,
        Type::Value(state),
        vec![Type::Value(state), Type::I64],
    );
    let reset = b.forward(
        player,
        owner,
        2,
        &MethodDefinition {
            signature: &signature,
            params: &[
                named("state"),
                ParamDefinition {
                    name: "delay",
                    flags: 0x1010,
                },
            ],
            ..definition
        },
    );
    let delay = b.builder.param(reset, 1);
    b.builder.set_constant(delay, &Constant::I64(12));

    // static bool TryFind(in int, out int, ref T) with everything `in` needs
    let in_attribute =
        b.builder
            .type_ref(b.runtime, "System.Runtime.InteropServices", "InAttribute");
    let read_only = b.builder.type_ref(
        b.runtime,
        "System.Runtime.CompilerServices",
        "IsReadOnlyAttribute",
    );
    let read_only = b
        .builder
        .method_ref(read_only, ".ctor", method(true, Type::Void, vec![]));
    let signature = generic(
        1,
        method(
            false,
            Type::Bool,
            vec![
                Type::by_ref(Type::I32),
                Type::by_ref(Type::I32),
                Type::Modified {
                    required: false,
                    modifier: in_attribute,
                    ty: Box::new(Type::by_ref(Type::MethodParam(0))),
                },
            ],
        ),
    );
    let find = b.forward(
        player,
        owner,
        3,
        &MethodDefinition {
            name: "TryFind",
            flags: METHOD | STATIC,
            impl_flags: 0,
            signature: &signature,
            params: &[
                ParamDefinition {
                    name: "id",
                    flags: 1,
                },
                ParamDefinition {
                    name: "found",
                    flags: 2,
                },
                named("other"),
            ],
        },
    );
    b.builder.add_generic_param(find, "T", 0);
    let id = b.builder.param(find, 0);
    b.builder.add_attribute(id, read_only, &[], &[]);

    // More arguments than there are short instructions for, of all kinds.
    let key = [0xb0, 0x3f, 0x5f, 0x7f, 0x11, 0xd5, 0x0a, 0x3a];
    let collections = b
        .builder
        .assembly_ref("System.Collections", [10, 0, 0, 0], &key);
    let list = b
        .builder
        .type_ref(collections, "System.Collections.Generic", "List`1");
    let params = vec![
        Type::array(Type::I32),
        Type::MultiArray {
            element: Box::new(Type::F64),
            rank: 2,
            sizes: vec![],
            lower_bounds: vec![0, 0],
        },
        Type::Generic {
            value_type: false,
            name: list,
            arguments: vec![Type::array(owner.clone())],
        },
        Type::IntPtr,
        Type::Char,
        Type::Object,
        Type::U64,
    ];
    let names: Vec<_> = ["a", "b", "c", "d", "e", "f", "g"].map(named).into();
    let signature = method(true, Type::array(Type::String), params);
    b.forward(
        player,
        owner,
        4,
        &MethodDefinition {
            name: "Many",
            flags: METHOD,
            impl_flags: 0,
            signature: &signature,
            params: &names,
        },
    );
}

fn property_and_event(b: &mut Bindings, player: Token) {
    let owner = Type::Class(player);
    let field = b.interop("GameField");
    let object = Type::Class(b.object);
    let get = generic(
        2,
        method(false, Type::MethodParam(1), vec![object.clone(), Type::I32]),
    );
    let set = generic(
        2,
        method(
            false,
            Type::Void,
            vec![object, Type::I32, Type::MethodParam(1)],
        ),
    );
    let get = b.builder.method_ref(field, "Get", get);
    let get = b.builder.method_spec(get, &[owner.clone(), Type::I32]);
    let set = b.builder.method_ref(field, "Set", set);
    let set = b.builder.method_spec(set, &[owner, Type::I32]);

    let signature = method(true, Type::I32, vec![]);
    let getter = b.builder.define_method(
        player,
        &MethodDefinition {
            name: "get_Score",
            flags: METHOD | SPECIAL,
            impl_flags: 0,
            signature: &signature,
            params: &[],
        },
    );
    let mut code = Code::new();
    code.load_arg(0)
        .load_i32(5)
        .call(Opcode::Call, get, 2, true)
        .ret();
    b.builder.set_body(getter, &code, &[]);

    let value = ParamDefinition {
        name: "value",
        flags: 0,
    };
    let signature = method(true, Type::Void, vec![Type::I32]);
    let setter = b.builder.define_method(
        player,
        &MethodDefinition {
            name: "set_Score",
            flags: METHOD | SPECIAL,
            impl_flags: 0,
            signature: &signature,
            params: &[value],
        },
    );
    let mut code = Code::new();
    code.load_arg(0)
        .load_i32(5)
        .load_arg(1)
        .call(Opcode::Call, set, 3, false)
        .ret();
    b.builder.set_body(setter, &code, &[]);
    let signature = PropertySig {
        has_this: true,
        ty: Type::I32,
        params: vec![],
    };
    let score = b
        .builder
        .define_property(player, "Score", &signature, Some(getter), Some(setter));
    let original = b.interop("OriginalNameAttribute");
    let original = b.builder.method_ref(
        original,
        ".ctor",
        method(true, Type::Void, vec![Type::String]),
    );
    b.builder
        .add_attribute(score, original, &[Value::string("<Score>")], &[]);

    let action = b.system("Action");
    let signature = method(true, Type::Void, vec![Type::Class(action)]);
    let accessors = ["add_Died", "remove_Died"].map(|name| {
        let definition = MethodDefinition {
            name,
            flags: METHOD | SPECIAL,
            impl_flags: 0,
            signature: &signature,
            params: &[value],
        };
        let accessor = b.builder.define_method(player, &definition);
        b.builder.set_body(accessor, Code::new().ret(), &[]);
        accessor
    });
    b.builder
        .define_event(player, "Died", action, accessors[0], accessors[1]);
}

/// Methods without calls to the outside, to compare results with the same thing in C#.
fn plain_code(b: &mut Bindings, player: Token, counter: Token) {
    let mut define = |name: &str, ret: Type, params: Vec<Type>, code: &Code, locals: &[Type]| {
        let signature = method(false, ret, params);
        let definition = MethodDefinition {
            name,
            flags: METHOD | STATIC,
            impl_flags: 0,
            signature: &signature,
            params: &[],
        };
        let token = b.builder.define_method(player, &definition);
        b.builder.set_body(token, code, locals);
        token
    };
    let mut code = Code::new();
    code.token(Opcode::Ldsfld, counter)
        .load_i32(1)
        .op(Opcode::Add)
        .op(Opcode::Dup);
    code.token(Opcode::Stsfld, counter).ret();
    let count = define("Count", Type::I32, vec![], &code, &[]);

    // Sum of constants of every length, times the last of 300 locals, plus Count().
    let mut code = Code::new();
    code.load_i32(-1);
    for value in [8, 9, -128, 127, 128, 1_000_000, i32::MIN] {
        code.load_i32(value).op(Opcode::Add);
    }
    code.load_i32(3)
        .store_local(299)
        .load_local(299)
        .op(Opcode::Mul);
    code.call(Opcode::Call, count, 0, true)
        .op(Opcode::Add)
        .ret();
    define("Mix", Type::I32, vec![], &code, &vec![Type::I32; 300]);

    // Ten values on the stack at once.
    let mut code = Code::new();
    for value in 1..=10 {
        code.load_i64(value);
    }
    for _ in 1..10 {
        code.op(Opcode::Add);
    }
    code.op(Opcode::ConvR8)
        .load_f64(0.5)
        .op(Opcode::Add)
        .load_f32(0.25)
        .op(Opcode::Add)
        .ret();
    define("Deep", Type::F64, vec![], &code, &[]);
    let text = b.builder.user_string("it's \u{1f3b8} \u{e9}");
    let mut code = Code::new();
    code.load_string(text).ret();
    let signature = method(false, Type::String, vec![]);
    let definition = MethodDefinition {
        name: "Title",
        flags: METHOD | STATIC,
        impl_flags: 0,
        signature: &signature,
        params: &[],
    };
    let title = b.builder.define_method(player, &definition);
    b.builder.set_body(title, &code, &[]);

    // Calls through a pointer to a method.
    let target = method(false, Type::I32, vec![]);
    let site = b.builder.call_site(&target);
    let signature = method(false, Type::I32, vec![]);
    let indirect = b.builder.define_method(
        player,
        &MethodDefinition {
            name: "Indirect",
            signature: &signature,
            ..definition
        },
    );
    let mut code = Code::new();
    code.token(Opcode::Ldftn, count)
        .call(Opcode::Calli, site, 1, true)
        .ret();
    b.builder.set_body(indirect, &code, &[]);
}

/// `class Box<T> : Il2CppObject where T : class { T Open(T); class Lid<T, U> }`
fn generic_type(b: &mut Bindings) {
    let ty = b.class("Box`1", None, 20);
    let param = b.builder.add_generic_param(ty, "T", 0x4);
    let object = b.system("Object");
    b.builder.add_constraint(param, object);
    let base = b.constructor;
    b.constructor(ty, base);
    let this = Type::Generic {
        value_type: false,
        name: ty,
        arguments: vec![Type::TypeParam(0)],
    };
    let signature = method(true, Type::TypeParam(0), vec![Type::TypeParam(0)]);
    b.forward(
        ty,
        &this,
        0,
        &MethodDefinition {
            name: "Open",
            flags: METHOD,
            impl_flags: 0,
            signature: &signature,
            params: &[ParamDefinition {
                name: "key",
                flags: 0,
            }],
        },
    );
    let lid = b.class("Lid`1", Some(ty), 21);
    b.builder.add_generic_param(lid, "T", 0x4);
    b.builder.add_generic_param(lid, "U", 0);
    b.constructor(lid, base);
    let pair = b
        .builder
        .type_ref(b.runtime, "System.Collections.Generic", "KeyValuePair`2");
    let pair = Type::Generic {
        value_type: true,
        name: pair,
        arguments: vec![Type::TypeParam(0), Type::TypeParam(1)],
    };
    b.builder.define_field(lid, "pair", FIELD, &pair);
}

/// `class Callback : Il2CppDelegate` with an implicit conversion from `Action<int>`.
fn delegate(b: &mut Bindings) {
    let base = b.interop("Il2CppDelegate");
    let ty = b.class("Callback", None, 30);
    b.builder.set_base(ty, base);
    let constructor = b.builder.method_ref(
        base,
        ".ctor",
        method(true, Type::Void, vec![b.pointer.clone()]),
    );
    b.constructor(ty, constructor);
    let action = b.system("Action`1");
    let action = Type::Generic {
        value_type: false,
        name: action,
        arguments: vec![Type::I32],
    };
    let delegate = b.system("Delegate");
    let create = generic(
        1,
        method(false, Type::MethodParam(0), vec![Type::Class(delegate)]),
    );
    let create = b.builder.method_ref(base, "Create", create);
    let create = b.builder.method_spec(create, &[Type::Class(ty)]);
    let signature = method(false, Type::Class(ty), vec![action]);
    let convert = b.builder.define_method(
        ty,
        &MethodDefinition {
            name: "op_Implicit",
            flags: METHOD | STATIC | SPECIAL,
            impl_flags: 0,
            signature: &signature,
            params: &[ParamDefinition {
                name: "action",
                flags: 0,
            }],
        },
    );
    let mut code = Code::new();
    code.load_arg(0).call(Opcode::Call, create, 1, true).ret();
    b.builder.set_body(convert, &code, &[]);
}

/// An interface and a class that implements its method under another name.
fn interface(b: &mut Bindings) {
    let interface = b.builder.define_type(&TypeDefinition {
        namespace: "Game",
        name: "INamed",
        flags: PUBLIC | INTERFACE | ABSTRACT,
        ..Default::default()
    });
    let signature = method(true, Type::String, vec![]);
    const VIRTUAL: u16 = 0x1c6;
    let declaration = b.builder.define_method(
        interface,
        &MethodDefinition {
            name: "GetName",
            flags: VIRTUAL | 0x400,
            impl_flags: 0,
            signature: &signature,
            params: &[],
        },
    );
    let object = b.system("Object");
    let ty = b.builder.define_type(&TypeDefinition {
        namespace: "Game",
        name: "Named",
        flags: PUBLIC,
        base: Some(object),
        enclosing: None,
    });
    b.builder.add_interface(ty, interface);
    let plain = method(true, Type::Void, vec![]);
    let base = b.builder.method_ref(object, ".ctor", plain.clone());
    let constructor = b.builder.define_method(
        ty,
        &MethodDefinition {
            name: ".ctor",
            flags: CONSTRUCTOR,
            impl_flags: 0,
            signature: &plain,
            params: &[],
        },
    );
    let mut code = Code::new();
    code.load_arg(0).call(Opcode::Call, base, 1, false).ret();
    b.builder.set_body(constructor, &code, &[]);
    let body = b.builder.define_method(
        ty,
        &MethodDefinition {
            name: "Game.INamed.GetName",
            flags: 0x1e1,
            impl_flags: 0,
            signature: &signature,
            params: &[],
        },
    );
    let text = b.builder.user_string("plain");
    let mut code = Code::new();
    code.load_string(text).ret();
    b.builder.set_body(body, &code, &[]);
    b.builder.override_method(ty, body, declaration);
}

/// As big as the bindings of the whole game: every table needs wide columns.
pub fn large(types: u32, methods: u32) -> Vec<u8> {
    let mut b = Bindings::new("Large");
    let base = b.constructor;
    let original = b.interop("OriginalNameAttribute");
    let original = b.builder.method_ref(
        original,
        ".ctor",
        method(true, Type::Void, vec![Type::String]),
    );
    let all: Vec<_> = (0..types)
        .map(|index| b.class(&format!("Type{index}"), None, index as i32))
        .collect();
    for (index, &ty) in (0..).zip(&all) {
        b.constructor(ty, base);
        let owner = Type::Class(ty);
        let other = Type::Class(all[(index as usize * 7919) % all.len()]);
        for number in 0..methods - 1 {
            let params = [other.clone(), Type::I32, Type::by_ref(Type::F32)];
            let params = params[..number as usize % 4].to_vec();
            let signature = method(
                number % 3 != 0,
                if number % 2 == 0 {
                    Type::Void
                } else {
                    other.clone()
                },
                params,
            );
            let name = format!("Method{}", (index + number) % 60_000);
            let params =
                ["target", "count", "speed"].map(|name| ParamDefinition { name, flags: 0 });
            let token = b.forward(
                ty,
                &owner,
                number as i32,
                &MethodDefinition {
                    name: &name,
                    flags: METHOD | if signature.has_this { 0 } else { STATIC },
                    impl_flags: 0,
                    signature: &signature,
                    params: &params[..signature.params.len()],
                },
            );
            if number % 5 == 0 {
                b.builder.add_attribute(
                    token,
                    original,
                    &[Value::string(format!("<{index}>{number}"))],
                    &[],
                );
            }
        }
        for number in 0..4 {
            b.builder
                .define_field(ty, &format!("field{number}"), FIELD, &other);
        }
    }
    b.builder.finish().unwrap()
}
