//! Code no C# compiler writes: what somebody would do who wants out of the sandbox.

mod support {
    pub mod game;
    pub mod sdk;
}

use patchbay_check::{Checked, Context, Dll, Mod, check_mod};
use patchbay_clr::*;
use support::sdk::{WORLD, manifest};

const STATIC: u16 = 0x16;
const STRUCT: u32 = 0x109;
const VALUE_SIZED: u32 = 0x111;

struct Crafted {
    builder: AssemblyBuilder,
    runtime: Token,
    class: Token,
    /// Jumps to put into the finished file: marker, opcode, distance.
    jumps: Vec<(u8, u8, i32)>,
}

impl Crafted {
    fn new() -> Self {
        let mut builder = AssemblyBuilder::new("Crafted", [1, 0, 0, 0]);
        let runtime = builder.assembly_ref("System.Runtime", [10, 0, 0, 0], &[]);
        let object = builder.type_ref(runtime, "System", "Object");
        let class = builder.define_type(&TypeDefinition {
            namespace: "",
            name: "Evil",
            flags: 1,
            base: Some(object),
            enclosing: None,
        });
        Self {
            builder,
            runtime,
            class,
            jumps: Vec::new(),
        }
    }

    fn system(&mut self, namespace: &str, name: &str) -> Token {
        self.builder.type_ref(self.runtime, namespace, name)
    }

    fn structure(&mut self, name: &str, flags: u32) -> Token {
        let base = self.system("System", "ValueType");
        let definition = TypeDefinition {
            namespace: "",
            name,
            flags,
            base: Some(base),
            enclosing: None,
        };
        self.builder.define_type(&definition)
    }

    fn method(&mut self, ty: Token, name: &str, flags: u16, ret: Type, params: Vec<Type>) -> Token {
        let names = vec![
            ParamDefinition {
                name: "x",
                flags: 0
            };
            params.len()
        ];
        let signature = MethodSig::new(flags & 0x10 == 0, ret, params);
        self.builder.define_method(
            ty,
            &MethodDefinition {
                name,
                flags,
                impl_flags: 0,
                signature: &signature,
                params: &names,
            },
        )
    }

    /// A static method with this code.
    fn code(
        &mut self,
        ret: Type,
        params: Vec<Type>,
        locals: &[Type],
        write: impl FnOnce(&mut Self, &mut Code),
    ) -> Token {
        let method = self.method(self.class, "Run", STATIC, ret, params);
        let mut code = Code::new();
        write(self, &mut code);
        self.builder.set_body(method, &code, locals);
        method
    }

    /// The writer only knows straight code. This leaves room for a jump over `distance` bytes, seen
    /// from its end. It takes five bytes.
    fn jump(&mut self, code: &mut Code, opcode: u8, distance: i32) {
        let marker = self.jumps.len() as u8;
        self.jumps.push((marker, opcode, distance));
        code.load_i32(i32::from_le_bytes([marker, 0x5a, 0xc3, 0x5a]));
    }

    fn check(self) -> Checked {
        let mut dll = self.builder.finish().unwrap();
        for (marker, opcode, distance) in self.jumps {
            let pattern = [0x20, marker, 0x5a, 0xc3, 0x5a];
            let at = dll.windows(5).position(|window| window == pattern).unwrap();
            dll[at] = opcode;
            dll[at + 1..at + 5].copy_from_slice(&distance.to_le_bytes());
        }
        let dll = Dll::parse("Crafted.dll", dll, None).unwrap();
        let subject = Mod::new(
            manifest("tester.crafted", &["Crafted.dll"], "", ""),
            vec![dll],
        );
        check_mod(&subject, &Context::new(&WORLD.game, &WORLD.platform))
    }

    /// Checks it and expects that it is refused for this reason.
    fn assert_unsafe(self, reason: &str) {
        let checked = self.check();
        let notes: Vec<_> = checked
            .diagnostics
            .iter()
            .flat_map(|problem| &problem.notes)
            .collect();
        assert!(
            checked
                .diagnostics
                .iter()
                .any(|problem| problem.code.id == "PB4003"),
            "not noticed: {reason}"
        );
        assert!(
            notes.iter().any(|note| note.contains(reason)),
            "`{reason}` is not in {notes:?}"
        );
    }

    fn assert_safe(self) {
        let checked = self.check();
        // It has no mod class, which shows that the check did not stop early.
        let codes: Vec<_> = checked
            .diagnostics
            .iter()
            .map(|problem| problem.code.id)
            .collect();
        assert!(codes.contains(&"PB4013"), "{codes:?}");
        assert!(
            !codes.iter().any(|code| code.starts_with("PB400")),
            "{:?}",
            checked.diagnostics
        );
    }
}

const CONFUSED: &str = "treats data as another type";

#[test]
fn an_upcast_is_fine() {
    let mut crafted = Crafted::new();
    crafted.code(Type::Object, vec![Type::String], &[], |_, code| {
        code.load_arg(0).ret();
    });
    crafted.assert_safe();
}

#[test]
fn one_class_as_another() {
    let mut crafted = Crafted::new();
    crafted.code(Type::String, vec![Type::Object], &[], |_, code| {
        code.load_arg(0).ret();
    });
    crafted.assert_unsafe(CONFUSED);
}

#[test]
fn a_number_as_an_object() {
    let mut crafted = Crafted::new();
    crafted.code(Type::Object, vec![Type::I64], &[], |crafted, code| {
        let string = crafted.builder.type_token(&Type::String);
        code.load_arg(0).token(Opcode::Box, string).ret();
    });
    crafted.assert_unsafe(CONFUSED);
}

#[test]
fn an_object_as_a_number() {
    let mut crafted = Crafted::new();
    crafted.code(Type::I64, vec![Type::Object], &[], |_, code| {
        code.load_arg(0).op(Opcode::ConvI8).ret();
    });
    crafted.assert_unsafe("turns a reference into a number");
}

#[test]
fn a_number_as_an_address() {
    let mut crafted = Crafted::new();
    crafted.code(Type::I32, vec![Type::I64], &[], |_, code| {
        code.load_arg(0).op(Opcode::ConvI).op(Opcode::LdindI4).ret();
    });
    crafted.assert_unsafe("accesses memory through an address");
}

#[test]
fn a_call_through_an_address() {
    let mut crafted = Crafted::new();
    crafted.code(Type::Void, vec![Type::I64], &[], |crafted, code| {
        let site = crafted
            .builder
            .call_site(&MethodSig::new(false, Type::Void, vec![]));
        code.load_arg(0)
            .op(Opcode::ConvI)
            .call(Opcode::Calli, site, 1, false)
            .ret();
    });
    crafted.assert_unsafe("calls code through an address");
}

/// Makes a delegate of .NET, which gives an `object`, from a method that takes something else.
fn delegate_to(param: Type) -> Crafted {
    let mut crafted = Crafted::new();
    let target = crafted.method(crafted.class, "Target", STATIC, Type::Void, vec![param]);
    crafted.builder.set_body(target, Code::new().ret(), &[]);
    let callback = crafted.system("System.Threading", "WaitCallback");
    let signature = MethodSig::new(true, Type::Void, vec![Type::Object, Type::IntPtr]);
    let constructor = crafted.builder.method_ref(callback, ".ctor", signature);
    crafted.code(Type::Object, vec![], &[], |_, code| {
        code.op(Opcode::Ldnull)
            .token(Opcode::Ldftn, target)
            .call(Opcode::Newobj, constructor, 2, true)
            .ret();
    });
    crafted
}

#[test]
fn a_delegate_with_other_parameters() {
    delegate_to(Type::Object).assert_safe();
    delegate_to(Type::String).assert_unsafe("makes a delegate from a method with other parameters");
}

/// Uses `Func<from>` as `Func<to>`.
fn function_returning(from: Type, to: Type) -> Crafted {
    let mut crafted = Crafted::new();
    let function = crafted.system("System", "Func`1");
    let of = |argument| Type::Generic {
        value_type: false,
        name: function,
        arguments: vec![argument],
    };
    crafted.code(of(to), vec![of(from)], &[], |_, code| {
        code.load_arg(0).ret();
    });
    crafted
}

#[test]
fn a_delegate_with_another_result() {
    function_returning(Type::String, Type::Object).assert_safe();
    function_returning(Type::Object, Type::String).assert_unsafe(CONFUSED);
}

#[test]
fn an_element_of_a_derived_array_is_overwritten() {
    let mut crafted = Crafted::new();
    crafted.code(
        Type::Void,
        vec![Type::array(Type::Object), Type::Object],
        &[],
        |crafted, code| {
            let object = crafted.builder.type_token(&Type::Object);
            // Without `readonly.`, .NET would notice that it is an array of strings.
            code.load_arg(0)
                .load_i32(0)
                .op(Opcode::Readonly)
                .token(Opcode::Ldelema, object);
            code.load_arg(1).op(Opcode::StindRef).ret();
        },
    );
    crafted.assert_unsafe(CONFUSED);
}

#[test]
fn a_reference_to_a_dead_variable() {
    let mut crafted = Crafted::new();
    crafted.code(
        Type::by_ref(Type::String),
        vec![],
        &[Type::String],
        |_, code| {
            code.load_local_address(0).ret();
        },
    );
    crafted.assert_unsafe("memory that disappears");
}

#[test]
fn a_struct_gives_away_a_reference_to_itself() {
    let mut crafted = Crafted::new();
    let ty = crafted.structure("Leaky", STRUCT);
    let field = crafted.builder.define_field(ty, "text", 6, &Type::String);
    let method = crafted.method(ty, "Get", 6, Type::by_ref(Type::String), vec![]);
    crafted.builder.set_body(
        method,
        Code::new().load_arg(0).token(Opcode::Ldflda, field).ret(),
        &[],
    );
    crafted.assert_unsafe("memory that disappears");
}

/// `new Span<byte>(stackalloc byte[size], length)`, where the two are in a local each.
fn span(size_type: Type, write: impl FnOnce(&mut Crafted, &mut Code)) -> Crafted {
    let mut crafted = Crafted::new();
    let name = crafted.system("System", "Span`1");
    let span = Type::Generic {
        value_type: true,
        name,
        arguments: vec![Type::U8],
    };
    let parent = crafted.builder.type_token(&span);
    let signature = MethodSig::new(true, Type::Void, vec![Type::pointer(Type::Void), Type::I32]);
    let constructor = crafted.builder.method_ref(parent, ".ctor", signature);
    crafted.code(
        Type::Void,
        vec![Type::I32],
        &[size_type, Type::I32, span],
        |crafted, code| {
            write(crafted, code);
            code.load_local(0).op(Opcode::ConvU).op(Opcode::Localloc);
            code.load_local(1)
                .call(Opcode::Newobj, constructor, 2, true)
                .store_local(2)
                .ret();
        },
    );
    crafted
}

#[test]
fn a_span_is_as_long_as_its_memory() {
    const UNKNOWN: &str = "memory of unknown size";
    span(Type::I32, |_, code| {
        code.load_arg(0).store_local(0).load_local(0).store_local(1);
    })
    .assert_safe();
    span(Type::I32, |_, code| {
        code.load_i32(8).store_local(0).load_i32(9).store_local(1);
    })
    .assert_unsafe(UNKNOWN);
    // What is stored in a byte gets cut off: 300 becomes 44.
    span(Type::U8, |_, code| {
        code.load_i32(300)
            .store_local(0)
            .load_i32(300)
            .store_local(1);
    })
    .assert_unsafe(UNKNOWN);
    span(Type::I32, |_, code| {
        code.load_arg(0)
            .store_local(0)
            .load_i32(9)
            .store_arg(0)
            .load_arg(0)
            .store_local(1);
    })
    .assert_unsafe(UNKNOWN);
    // On one of two paths, the argument is replaced in between.
    span(Type::I32, |crafted, code| {
        code.load_arg(0).store_local(0).load_arg(0);
        crafted.jump(code, 0x39, 4);
        // Four bytes: `ldc.i4.s 99`, `starg.s 0`.
        code.load_i32(99).store_arg(0).load_arg(0).store_local(1);
    })
    .assert_unsafe(UNKNOWN);
}

/// The compiler's helper for elements of inline arrays, and a loop over an array with eight.
fn inline_array_loop(end: i32, uses_after: bool) -> Crafted {
    let mut crafted = Crafted::new();
    let system = "System.Runtime.CompilerServices";
    let array = crafted.structure("Eight", STRUCT);
    crafted.builder.define_field(array, "first", 1, &Type::I32);
    let attribute = crafted.system(system, "InlineArrayAttribute");
    let signature = MethodSig::new(true, Type::Void, vec![Type::I32]);
    let constructor = crafted.builder.method_ref(attribute, ".ctor", signature);
    crafted.builder.add_attribute(
        array,
        constructor,
        &[Value::Constant(Constant::I32(8))],
        &[],
    );

    let object = crafted.system("System", "Object");
    let helpers = crafted.builder.define_type(&TypeDefinition {
        namespace: "",
        name: "<PrivateImplementationDetails>",
        flags: VALUE_SIZED,
        base: Some(object),
        enclosing: None,
    });
    let (buffer, element) = (Type::MethodParam(0), Type::MethodParam(1));
    let signature = MethodSig {
        generic_count: 2,
        ..MethodSig::new(
            false,
            Type::by_ref(element.clone()),
            vec![Type::by_ref(buffer.clone()), Type::I32],
        )
    };
    let names = [
        ParamDefinition {
            name: "buffer",
            flags: 0,
        },
        ParamDefinition {
            name: "index",
            flags: 0,
        },
    ];
    let helper = crafted.builder.define_method(
        helpers,
        &MethodDefinition {
            name: "InlineArrayElementRef",
            flags: 0x13,
            impl_flags: 0,
            signature: &signature,
            params: &names,
        },
    );
    crafted.builder.add_generic_param(helper, "TBuffer", 0);
    crafted.builder.add_generic_param(helper, "TElement", 0);
    let class = crafted.system(system, "Unsafe");
    let (from, to) = (
        Type::by_ref(Type::MethodParam(0)),
        Type::by_ref(Type::MethodParam(1)),
    );
    let signature = MethodSig {
        generic_count: 2,
        ..MethodSig::new(false, to, vec![from.clone()])
    };
    let convert = crafted.builder.method_ref(class, "As", signature);
    let convert = crafted
        .builder
        .method_spec(convert, &[buffer, element.clone()]);
    let signature = MethodSig {
        generic_count: 1,
        ..MethodSig::new(false, from.clone(), vec![from, Type::I32])
    };
    let add = crafted.builder.method_ref(class, "Add", signature);
    let add = crafted.builder.method_spec(add, &[element]);
    let mut code = Code::new();
    code.load_arg(0)
        .call(Opcode::Call, convert, 1, true)
        .load_arg(1)
        .call(Opcode::Call, add, 2, true)
        .ret();
    crafted.builder.set_body(helper, &code, &[]);

    let get = crafted
        .builder
        .method_spec(helper, &[Type::Value(array), Type::I32]);
    crafted.code(
        Type::Void,
        vec![],
        &[Type::Value(array), Type::I32],
        |crafted, code| {
            let element = |code: &mut Code| {
                // Ten bytes.
                code.load_local_address(0)
                    .load_local(1)
                    .call(Opcode::Call, get, 2, true)
                    .op(Opcode::LdindI4)
                    .op(Opcode::Pop);
            };
            code.load_i32(0).store_local(1);
            crafted.jump(code, 0x38, 14);
            element(code);
            // Four bytes.
            code.load_local(1)
                .load_i32(1)
                .op(Opcode::Add)
                .store_local(1);
            let test = if (-1..=8).contains(&end) { 2 } else { 3 };
            code.load_local(1).load_i32(end);
            crafted.jump(code, 0x3f, -(10 + 4 + test + 5));
            if uses_after {
                element(code);
            }
            code.ret();
        },
    );
    crafted
}

#[test]
fn an_inline_array_ends_somewhere() {
    const BEYOND: &str = "uses an inline array beyond its end";
    inline_array_loop(8, false).assert_safe();
    inline_array_loop(9, false).assert_unsafe(BEYOND);
    // The counter is eight then.
    inline_array_loop(8, true).assert_unsafe(BEYOND);
}

#[test]
fn addresses_hidden_in_a_union() {
    // As with `[FieldOffset(0)] long Number; [FieldOffset(0)] ObjectPointer Pointer;`
    let mut crafted = Crafted::new();
    let patchbay = crafted.builder.assembly_ref("Patchbay", [1, 0, 0, 0], &[]);
    let pointer = crafted
        .builder
        .type_ref(patchbay, "Patchbay.Interop", "ObjectPointer");
    let union = crafted.structure("Union", 0x111);
    for (name, ty) in [("number", Type::I64), ("pointer", Type::Value(pointer))] {
        let field = crafted.builder.define_field(union, name, 6, &ty);
        crafted.builder.set_field_offset(field, 0);
    }
    crafted.assert_unsafe("in the same place of `Union`");
}

#[test]
fn circles_come_to_an_end() {
    let mut crafted = Crafted::new();
    // `T : U where U : T`, both classes.
    let signature = MethodSig {
        generic_count: 2,
        ..MethodSig::new(false, Type::String, vec![Type::MethodParam(0)])
    };
    let method = crafted.builder.define_method(
        crafted.class,
        &MethodDefinition {
            name: "Round",
            flags: STATIC,
            impl_flags: 0,
            signature: &signature,
            params: &[ParamDefinition::default()],
        },
    );
    for (index, name) in ["T", "U"].into_iter().enumerate() {
        let param = crafted.builder.add_generic_param(method, name, 4);
        let other = crafted
            .builder
            .type_token(&Type::MethodParam(1 - index as u32));
        crafted.builder.add_constraint(param, other);
    }
    crafted
        .builder
        .set_body(method, Code::new().load_arg(0).ret(), &[]);

    // An enum whose number is the enum itself, and a class that derives from itself.
    let base = crafted.system("System", "Enum");
    let definition = TypeDefinition {
        namespace: "",
        name: "Endless",
        flags: 0x101,
        base: Some(base),
        enclosing: None,
    };
    let endless = crafted.builder.define_type(&definition);
    crafted
        .builder
        .define_field(endless, "value__", 0x606, &Type::Value(endless));
    let class = crafted.builder.define_type(&TypeDefinition {
        name: "Loop",
        flags: 1,
        base: None,
        ..definition
    });
    crafted.builder.set_base(class, class);
    crafted.code(
        Type::Value(endless),
        vec![Type::Class(class)],
        &[],
        |_, code| {
            code.load_arg(0).ret();
        },
    );
    crafted.assert_unsafe(CONFUSED);
}

#[test]
fn members_of_patchbay_that_are_not_public() {
    let mut crafted = Crafted::new();
    let patchbay = crafted.builder.assembly_ref("Patchbay", [1, 0, 0, 0], &[]);
    let original = crafted.builder.type_ref(patchbay, "Patchbay", "Original");
    let state = crafted
        .builder
        .type_ref(patchbay, "Patchbay.Internal", "CallState");
    let signature = MethodSig::new(
        true,
        Type::Void,
        vec![Type::by_ref(Type::Value(state)), Type::I32],
    );
    let constructor = crafted.builder.method_ref(original, ".ctor", signature);
    crafted.code(
        Type::Void,
        vec![Type::by_ref(Type::Value(state))],
        &[],
        |_, code| {
            code.load_arg(0)
                .load_i32(0)
                .call(Opcode::Newobj, constructor, 2, true)
                .op(Opcode::Pop)
                .ret();
        },
    );
    let codes: Vec<_> = crafted
        .check()
        .diagnostics
        .iter()
        .map(|problem| problem.code.id)
        .collect();
    assert!(codes.contains(&"PB4017"), "{codes:?}");
}

#[test]
fn an_assembly_for_a_newer_dotnet() {
    let mut builder = AssemblyBuilder::new("Newer", [1, 0, 0, 0]);
    builder.assembly_ref("System.Runtime", [11, 0, 0, 0], &[]);
    let dll = Dll::parse("Newer.dll", builder.finish().unwrap(), None).unwrap();
    let subject = Mod::new(manifest("tester.newer", &["Newer.dll"], "", ""), vec![dll]);
    let checked = check_mod(&subject, &Context::new(&WORLD.game, &WORLD.platform));
    let codes: Vec<_> = checked
        .diagnostics
        .iter()
        .map(|problem| problem.code.id)
        .collect();
    assert_eq!(codes, ["PB4020"]);
}
