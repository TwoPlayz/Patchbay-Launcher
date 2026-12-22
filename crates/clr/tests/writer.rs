//! Reads back what the writer produced. `dotnet.rs` asks the real runtime about the same files.

#[path = "support/dump.rs"]
#[allow(dead_code)]
mod dump;
#[path = "support/sample.rs"]
mod sample;

use dump::show;
use patchbay_clr::*;

fn builder() -> (AssemblyBuilder, Token) {
    let mut builder = AssemblyBuilder::new("Test", [1, 0, 0, 0]);
    let ty = builder.define_type(&TypeDefinition {
        namespace: "Ns",
        name: "T",
        flags: 1,
        ..Default::default()
    });
    (builder, ty)
}

fn static_method<'a>(name: &'a str, signature: &'a MethodSig) -> MethodDefinition<'a> {
    MethodDefinition {
        name,
        flags: 0x16,
        impl_flags: 0,
        signature,
        params: &[],
    }
}

fn problem(builder: AssemblyBuilder) -> String {
    builder.finish().unwrap_err().to_string()
}

#[test]
fn members_added_in_any_order_end_up_with_their_type() {
    let assembly = Assembly::parse(sample::small()).unwrap();
    assert_eq!(
        (assembly.name(), assembly.version()),
        ("Sample", [1, 2, 3, 4])
    );
    assert_eq!(assembly.native_code(), None);
    let names = |ty: &str| -> Vec<&str> {
        assembly
            .find_type(ty)
            .unwrap()
            .methods()
            .map(|method| method.name())
            .collect()
    };
    assert_eq!(names("Game.Boss"), [".ctor"]);
    assert_eq!(
        names("Game.Player")[..4],
        [".ctor", "Move", "Reset", "Reset"]
    );
    let vector = assembly.find_type("Game.Vector").unwrap();
    assert_eq!(vector.layout(), Some((0, 16)));
    let offsets: Vec<_> = vector
        .fields()
        .map(|field| (field.name(), field.offset()))
        .collect();
    assert_eq!(
        offsets,
        [
            ("x", Some(0)),
            ("y", Some(4)),
            ("z", Some(8)),
            ("bits", Some(0))
        ]
    );

    // The code was written when the rows of its targets were still different.
    let player = assembly.find_type("Game.Player").unwrap();
    let mix = player
        .methods()
        .find(|method| method.name() == "Mix")
        .unwrap()
        .body()
        .unwrap()
        .unwrap();
    assert_eq!(mix.locals.len(), 300);
    let call = mix
        .instructions
        .iter()
        .find(|at| at.opcode == Opcode::Call)
        .unwrap();
    let Operand::Token(target) = call.operand else {
        panic!("{call:?}")
    };
    assert_eq!(assembly.resolve_member(target).unwrap().name, "Count");

    let find = player
        .methods()
        .find(|method| method.name() == "TryFind")
        .unwrap();
    let id = find.params().next().unwrap();
    assert_eq!((id.name(), id.sequence(), id.flags()), ("id", 1, 1));
    let attribute = id.attributes().next().unwrap().type_name().unwrap();
    assert_eq!(
        &*attribute.name,
        "System.Runtime.CompilerServices.IsReadOnlyAttribute"
    );
    let score = player.properties().next().unwrap();
    assert_eq!(score.setter().unwrap().name(), "set_Score");
    let original = score.attributes().next().unwrap().values().unwrap();
    assert_eq!(original.positional, [Value::string("<Score>")]);
}

#[test]
fn everything_written_can_be_read_without_an_error() {
    for file in [sample::small(), sample::large(300, 8)] {
        let assembly = Assembly::parse(file).unwrap();
        let text = dump::dump(&assembly, None);
        let bad = text.lines().find(|line| line.contains("error"));
        assert_eq!(bad, None);
    }
}

#[test]
fn the_same_input_gives_the_same_file() {
    assert_eq!(sample::small(), sample::small());
    let id = |file| Assembly::parse(file).unwrap().module_version_id().unwrap();
    assert_ne!(id(sample::small()), id(sample::large(1, 2)));
}

/// More than 65535 rows and heaps above 64 KiB change the width of nearly every column.
#[test]
fn large_tables_are_read_back() {
    let assembly = Assembly::parse(sample::large(9_000, 10)).unwrap();
    assert_eq!(assembly.row_count(Table::MethodDef), 90_000);
    assert!(assembly.row_count(Table::Param) > 65_535);
    let ty = assembly.find_type("Game.Type8999").unwrap();
    assert_eq!(ty.methods().count(), 10);
    let last = ty.methods().last().unwrap();
    assert_eq!(last.name(), "Method9007");
    let body = last.body().unwrap().unwrap();
    let Operand::Token(begin) = body.instructions[3].operand else {
        panic!("{body:?}")
    };
    let begin = assembly.resolve_member(begin).unwrap();
    assert_eq!(begin.name, "Begin");
    assert_eq!(
        show(&begin.generic_arguments[0]),
        "class [Large]Game.Type8999"
    );
}

#[test]
fn stack_depth_is_worked_out() {
    let (mut b, ty) = builder();
    let signature = MethodSig::new(false, Type::I32, vec![]);
    let deep = b.define_method(ty, &static_method("Deep", &signature));
    let mut code = Code::new();
    for _ in 0..12 {
        code.load_i32(1);
    }
    for _ in 0..11 {
        code.op(Opcode::Add);
    }
    b.set_body(deep, code.ret(), &[]);
    let assembly = Assembly::parse(b.finish().unwrap()).unwrap();
    let body = assembly.method(deep).unwrap().body().unwrap().unwrap();
    assert_eq!(body.max_stack, 12);
}

#[test]
fn mistakes_are_reported_when_finishing() {
    let (mut b, ty) = builder();
    b.define_field(ty, "zero\0", 6, &Type::I32);
    assert!(problem(b).contains("zero character"));

    let (mut b, _) = builder();
    b.define_type(&TypeDefinition {
        namespace: "Ns",
        name: "T",
        ..Default::default()
    });
    assert!(problem(b).contains("defined twice"));

    let (mut b, ty) = builder();
    b.define_field(ty, &"x".repeat(2000), 6, &Type::I32);
    assert!(problem(b).contains("too long"));

    let (mut b, ty) = builder();
    let signature = MethodSig::new(false, Type::Void, vec![]);
    let method = b.define_method(ty, &static_method("Under", &signature));
    b.set_body(method, Code::new().op(Opcode::Pop).ret(), &[]);
    assert!(problem(b).contains("stack"));

    let (mut b, ty) = builder();
    let field = b.define_field(ty, "f", 6, &Type::I32);
    b.set_field_offset(field, 0);
    b.set_field_offset(field, 4);
    assert!(problem(b).contains("twice"));

    let (mut b, ty) = builder();
    b.set_base(ty, Token::new(Table::TypeRef, 9));
    assert!(problem(b).contains("invalid value"));

    // Tokens that belong to nothing.
    let (mut b, ty) = builder();
    b.set_body(Token::new(Table::MethodDef, 3), Code::new().ret(), &[]);
    b.param(Token::new(Table::MethodDef, 3), 1);
    b.define_field(Token::ASSEMBLY, "f", 6, &Type::I32);
    b.define_field(ty, "f", 6, &Type::I32);
    assert!(problem(b).contains("MethodDef#3 is not in table MethodDef"));

    let (mut b, ty) = builder();
    let later = b.define_type(&TypeDefinition {
        name: "Later",
        ..Default::default()
    });
    b.define_field(later, "a", 6, &Type::I32);
    b.define_field(ty, "b", 6, &Type::I32);
    b.set_constant(Token::new(Table::Field, 7), &Constant::I32(1));
    assert!(problem(b).contains("Constant"));

    let (mut b, ty) = builder();
    for index in 0..0xffff {
        b.define_field(ty, &format!("f{index}"), 6, &Type::I32);
    }
    b.define_type(&TypeDefinition {
        name: "Empty",
        ..Default::default()
    });
    assert!(problem(b).contains("exactly 65535 rows"));
}
