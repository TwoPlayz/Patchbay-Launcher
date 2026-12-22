//! Reads two small assemblies compiled from `fixtures/Fixture.cs`, and thousands of damaged copies.

#[path = "support/dump.rs"]
mod dump;

use dump::show;
use patchbay_clr::*;
use std::path::Path;
use std::time::{Duration, Instant};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name),
    )
    .unwrap()
}

fn assembly(name: &str) -> Assembly {
    Assembly::parse(fixture(name)).unwrap()
}

fn method<'a>(assembly: &'a Assembly, ty: &str, name: &str) -> Method<'a> {
    assembly
        .find_type(ty)
        .unwrap()
        .methods()
        .find(|method| method.name() == name)
        .unwrap()
}

/// Line of `Fixture.cs` that contains this text, from 1.
fn line_of(text: &str) -> u32 {
    let source = String::from_utf8(fixture("Fixture.cs")).unwrap();
    let mut lines = (1..)
        .zip(source.lines())
        .filter(|(_, line)| line.contains(text));
    let (line, _) = lines.next().unwrap();
    assert!(lines.next().is_none(), "`{text}` occurs twice");
    line
}

#[test]
fn types_have_full_names_and_members_belong_to_them() {
    let assembly = assembly("Embedded.dll");
    assert_eq!(assembly.name(), "Embedded");
    assert_eq!(assembly.version(), [1, 0, 0, 0]);
    assert_eq!(assembly.native_code(), None);
    let inner = assembly.find_type("Fixture.Generic`1+Inner`1").unwrap();
    assert_eq!(inner.name(), "Inner`1");
    assert_eq!(
        inner.declaring_type().unwrap().full_name(),
        "Fixture.Generic`1"
    );
    let generics: Vec<_> = inner.generic_params().map(|param| param.name).collect();
    assert_eq!(generics, ["T", "U"]);
    let pair = inner.fields().next().unwrap();
    assert_eq!(pair.declaring_type().full_name(), inner.full_name());
    assert_eq!(
        show(&assembly.name_type(&pair.signature().unwrap())),
        "value [System.Runtime]System.ValueTuple`2<!0, !1>"
    );
    let level = assembly.find_type("Fixture.Level").unwrap();
    assert!(level.is_enum() && level.is_value_type());
    assert_eq!(level.enum_type(), Some(Type::U16));
    let high = level.fields().find(|field| field.name() == "High").unwrap();
    assert_eq!(high.constant().unwrap(), Some(Constant::U16(60000)));
    let everything = assembly.find_type("Fixture.EverythingAttribute").unwrap();
    let named = everything.properties().next().unwrap();
    assert_eq!(named.getter().unwrap().name(), "get_Named");
    assert_eq!(named.setter().unwrap().name(), "set_Named");
}

#[test]
fn members_used_by_code_are_resolved() {
    let assembly = assembly("Embedded.dll");
    let called = |name: &str| -> Vec<Member> {
        let body = method(&assembly, "Fixture.Code", name)
            .body()
            .unwrap()
            .unwrap();
        let tokens = body
            .instructions
            .iter()
            .filter_map(|instruction| match instruction.operand {
                Operand::Token(token)
                    if instruction.opcode.operand_kind() == OperandKind::Method =>
                {
                    Some(token)
                }
                _ => None,
            });
        tokens
            .map(|token| assembly.resolve_member(token).unwrap())
            .collect()
    };
    let simple = called("Simple");
    assert_eq!(
        simple[0].declaring_name(),
        Some(&TypeName::new("System.Console", "System.Console"))
    );
    assert_eq!(simple[0].name, "WriteLine");
    let expected = MethodSig::new(false, Type::Void, vec![Type::String]);
    assert_eq!(simple[0].signature, MemberSig::Method(expected));
    assert_eq!(
        simple[1].declaring_name(),
        Some(&TypeName::new("Embedded", "Fixture.Code"))
    );
    assert_eq!(simple[1].name, "Ticks");

    let pick = called("Pick");
    assert_eq!(
        show(&pick[0].declaring),
        "class [System.Runtime]System.IComparable`1<!!0>"
    );
    assert_eq!(pick[1].name, "Pick");
    assert_eq!(pick[1].generic_arguments, [Type::MethodParam(0)]);
}

#[test]
fn code_is_decoded() {
    let assembly = assembly("Embedded.dll");
    let body = |name| method(&assembly, "Fixture.Code", name).body().unwrap();
    assert_eq!(body("Ticks"), None);
    let simple = body("Simple").unwrap();
    let text = simple
        .instructions
        .iter()
        .find_map(|instruction| match instruction.operand {
            Operand::String(token) => assembly.user_string(token),
            _ => None,
        });
    assert_eq!(text.as_deref(), Some("caf\u{e9}"));
    let switch = body("Switch").unwrap();
    let targets = switch
        .instructions
        .iter()
        .find_map(|instruction| match &instruction.operand {
            Operand::Switch(targets) => Some(targets.len()),
            _ => None,
        });
    assert_eq!(targets, Some(5));
    let handlers = body("Handlers").unwrap();
    assert!(matches!(
        handlers
            .clauses
            .iter()
            .map(|clause| clause.kind)
            .collect::<Vec<_>>()[..],
        [
            ClauseKind::Filter { .. },
            ClauseKind::Catch(_),
            ClauseKind::Finally
        ]
    ));
}

#[test]
fn native_functions_and_resources_are_listed() {
    let assembly = assembly("Separate.dll");
    let import = method(&assembly, "Fixture.Code", "Ticks")
        .pinvoke()
        .unwrap();
    assert_eq!(
        (import.library, import.entry_point),
        ("kernel32.dll", "GetTickCount")
    );
    assert_eq!(
        assembly.native_libraries().collect::<Vec<_>>(),
        ["kernel32.dll"]
    );
    let resource = assembly.resources().next().unwrap();
    assert_eq!(resource.name(), "Fixture.project");
    assert_eq!(
        resource.data().unwrap(),
        Some(&fixture("Fixture.csproj")[..])
    );
}

#[test]
fn attribute_arguments_of_every_kind() {
    let assembly = assembly("Embedded.dll");
    let attribute = assembly
        .attributes(Token::ASSEMBLY)
        .find(|attribute| &*attribute.type_name().unwrap().name == "Fixture.EverythingAttribute")
        .unwrap();
    let AttributeValues { positional, named } = attribute.values().unwrap();
    let number = |value| Value::Constant(value);
    assert_eq!(positional[0], number(Constant::I32(-1)));
    assert_eq!(positional[1].as_str(), Some("text"));
    let Value::Type(name) = &positional[2] else {
        panic!("{:?}", positional[2])
    };
    let name = ReflectionName::parse(name).unwrap();
    let dictionary = "System.Collections.Generic.Dictionary`2+Enumerator";
    assert_eq!(name.ty, TypeName::new("System.Collections", dictionary));
    assert_eq!(name.arguments[1].suffixes, [Suffix::Array(1)]);
    let level = |value| Value::Enum {
        ty: TypeName::new("Embedded", "Fixture.Level"),
        value,
    };
    assert_eq!(positional[3], level(Constant::U16(60000)));
    assert_eq!(
        positional[4],
        Value::Array(vec![
            number(Constant::Char(97)),
            number(Constant::Char(0x20ac))
        ])
    );
    assert_eq!(
        positional[5],
        Value::Boxed(Box::new(number(Constant::F32(2.5))))
    );
    assert_eq!((&*named[0].name, named[0].is_field), ("Named", false));
    assert!(matches!(&named[0].value, Value::Array(values) if values.len() == 5));
    assert_eq!((&*named[1].name, named[1].is_field), ("Field", true));
}

#[test]
fn instructions_are_traced_to_their_source() {
    let embedded = assembly("Embedded.dll");
    let separate = assembly("Separate.dll");
    let pdbs = [
        (&embedded, embedded.embedded_pdb().unwrap().unwrap()),
        (&separate, Pdb::parse(fixture("Separate.pdb")).unwrap()),
    ];
    assert!(separate.embedded_pdb().unwrap().is_none());
    assert_eq!(
        separate.pdb_path().unwrap().as_deref(),
        Some("/out/obj/Fixture/release/Separate.pdb")
    );
    for (assembly, pdb) in pdbs {
        assert_eq!(assembly.pdb_id().unwrap(), Some(pdb.id()));
        let simple = method(assembly, "Fixture.Code", "Simple");
        let write = simple.body().unwrap().unwrap();
        let call = write
            .instructions
            .iter()
            .find(|at| at.opcode == Opcode::Call)
            .unwrap();
        let location = pdb.locate(simple.token(), call.offset).unwrap().unwrap();
        let line = line_of("Console.WriteLine(Literal);");
        assert_eq!(location.file, "/src/Fixture.cs");
        assert_eq!(
            location.span,
            Span {
                line,
                column: 13,
                end_line: line,
                end_column: 40
            }
        );

        // The second call comes after `#line hidden` and gets the closest line before it.
        let elsewhere = method(assembly, "Fixture.Code", "Elsewhere");
        let code = elsewhere.body().unwrap().unwrap().instructions;
        let last = code.iter().rfind(|at| at.opcode == Opcode::Call).unwrap();
        let location = pdb.locate(elsewhere.token(), last.offset).unwrap().unwrap();
        assert!(location.file.ends_with("Generated.cs"), "{}", location.file);
        assert_eq!(location.span.line, 1000);
        let points = pdb.sequence_points(elsewhere.token()).unwrap();
        assert!(points.iter().any(|point| point.span.is_none()));

        let ticks = method(assembly, "Fixture.Code", "Ticks");
        assert_eq!(pdb.locate(ticks.token(), 0), Ok(None));
    }
}

#[test]
fn files_of_other_kinds_are_named() {
    assert_eq!(Assembly::parse(Vec::new()).err(), Some(Error::NotManaged));
    assert_eq!(
        Assembly::parse(fixture("Fixture.cs")).err(),
        Some(Error::NotManaged)
    );
    assert!(
        Pdb::parse(b"Microsoft C/C++ MSF 7.00\r\n".to_vec())
            .is_err_and(|error| { error.to_string().contains("portable") })
    );
    assert!(Pdb::parse(fixture("Embedded.dll")).is_err());
}

/// Changes the four bytes at `offset` behind the first occurrence of `marker`.
fn patched(name: &str, marker: &[u8], offset: usize, change: impl Fn(u32) -> u32) -> Vec<u8> {
    let mut file = fixture(name);
    let at = file
        .windows(marker.len())
        .position(|window| window == marker)
        .unwrap()
        + offset;
    let slot = file[at..].first_chunk_mut().unwrap();
    *slot = change(u32::from_le_bytes(*slot)).to_le_bytes();
    file
}

#[test]
fn native_parts_are_reported() {
    // The CLI header starts with its size and version; the flags are at 16.
    let header = [72, 0, 0, 0, 2, 0, 5, 0];
    let mixed = Assembly::parse(patched("Embedded.dll", &header, 16, |flags| flags & !1)).unwrap();
    assert_eq!(mixed.native_code(), Some("it mixes .NET and native code"));
    let entry =
        Assembly::parse(patched("Embedded.dll", &header, 16, |flags| flags | 0x10)).unwrap();
    assert_eq!(entry.native_code(), Some("it has a native entry point"));
    let mut precompiled = patched("Embedded.dll", &header, 64, |_| 0x2000);
    let at = precompiled
        .windows(8)
        .position(|window| window == header)
        .unwrap();
    precompiled[at + 68] = 1;
    let precompiled = Assembly::parse(precompiled).unwrap();
    assert_eq!(
        precompiled.native_code(),
        Some("it contains precompiled native code")
    );
}

#[test]
fn what_the_runtime_could_read_differently_is_refused() {
    let error = |file| Assembly::parse(file).err().unwrap().to_string();
    let renamed = patched("Embedded.dll", b"#US\0", 0, |_| {
        u32::from_le_bytes(*b"#XY\0")
    });
    assert!(error(renamed).contains("unknown metadata stream `#XY`"));
    let blob = patched("Embedded.dll", b"#Blob\0\0\0", 0, |_| {
        u32::from_le_bytes(*b"#US\0")
    });
    assert!(Assembly::parse(blob).is_err());
    // The number of streams follows the version text.
    let streams = patched("Embedded.dll", b"v4.0.30319\0\0", 12, |_| 0xffff_0000);
    assert!(Assembly::parse(streams).is_err());
}

struct Random(u64);

impl Random {
    fn next(&mut self) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize
    }

    /// Changes a few bytes, a whole number, or cuts the end off.
    fn damage(&mut self, file: &mut Vec<u8>, from: usize) {
        const NUMBERS: [u32; 7] = [0, 1, 0x7f, 0xffff, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff];
        for _ in 0..=self.next() % 6 {
            let at = from + self.next() % (file.len() - from);
            match self.next() % 16 {
                0..10 => file[at] ^= 1 << (self.next() % 8),
                10..13 => file[at] = self.next() as u8,
                13..15 => {
                    if let Some(slot) = file[at..].first_chunk_mut() {
                        *slot = NUMBERS[self.next() % NUMBERS.len()].to_le_bytes();
                    }
                }
                _ if self.next().is_multiple_of(8) => file.truncate(at.max(from + 1)),
                _ => {}
            }
        }
    }
}

/// Reads everything there is. Errors are fine, panics and endless work are not.
fn read_all(file: Vec<u8>, pdb: Option<Vec<u8>>) -> bool {
    let Ok(assembly) = Assembly::parse(file) else {
        return false;
    };
    assembly.native_code();
    let _ = (assembly.pdb_id(), assembly.pdb_path());
    let pdb = match pdb {
        Some(pdb) => Pdb::parse(pdb).ok(),
        None => assembly.embedded_pdb().ok().flatten(),
    };
    dump::dump(&assembly, pdb.as_ref());
    true
}

/// `PATCHBAY_CLR_MUTATIONS` sets how many copies are tried per file, `PATCHBAY_CLR_VICTIM` names
/// one more DLL to damage.
#[test]
fn damaged_files_never_panic_or_hang() {
    let rounds =
        std::env::var("PATCHBAY_CLR_MUTATIONS").map_or(4000, |count| count.parse().unwrap());
    let find = |file: &[u8], text: &[u8]| {
        file.windows(text.len())
            .position(|window| window == text)
            .unwrap()
    };
    let mut victims = vec![
        ("Embedded.dll", fixture("Embedded.dll")),
        ("Separate.dll", fixture("Separate.dll")),
    ];
    if let Some(path) = std::env::var_os("PATCHBAY_CLR_VICTIM") {
        victims.push((
            "the DLL in PATCHBAY_CLR_VICTIM",
            std::fs::read(path).unwrap(),
        ));
    }
    let mut random = Random(0x1234_5678_9abc_def1);
    for (name, original) in &victims {
        // Damage somewhere in the file, in the metadata, and in the first tables.
        let metadata = find(original, b"BSJB");
        let tables = metadata + 0x6c;
        let mut readable = 0;
        let mut slowest = Duration::ZERO;
        for round in 0..rounds {
            let mut file = original.clone();
            match round % 3 {
                0 => random.damage(&mut file, 0),
                1 => random.damage(&mut file, metadata),
                _ => {
                    let rest = file.split_off((tables + 2000).min(file.len()));
                    random.damage(&mut file, tables);
                    file.extend(rest);
                }
            }
            let started = Instant::now();
            readable += u32::from(read_all(file, None));
            slowest = slowest.max(started.elapsed());
        }
        println!(
            "{name}: {readable} of {rounds} damaged copies were still readable, slowest {slowest:?}"
        );
        assert!(readable > 0 && readable < rounds);
        assert!(slowest < Duration::from_secs(20), "{name} took {slowest:?}");
    }
    let pdb = fixture("Separate.pdb");
    for _ in 0..rounds {
        let mut damaged = pdb.clone();
        random.damage(&mut damaged, 0);
        read_all(victims[1].1.clone(), Some(damaged));
    }
}

#[test]
fn deep_nesting_is_refused() {
    let nested = |depth: usize| {
        let mut b = AssemblyBuilder::new("Deep", [1, 0, 0, 0]);
        let mut enclosing = None;
        for _ in 0..depth {
            let definition = TypeDefinition {
                name: "T",
                flags: 2,
                enclosing,
                ..Default::default()
            };
            enclosing = Some(b.define_type(&definition));
        }
        Assembly::parse(b.finish().unwrap())
    };
    assert!(nested(60).is_ok());
    assert!(nested(5000).is_err_and(|error| error.to_string().contains("nested too deeply")));

    let mut b = AssemblyBuilder::new("Deep", [1, 0, 0, 0]);
    let ty = b.define_type(&TypeDefinition {
        name: "T",
        ..Default::default()
    });
    let deep = (0..5000).fold(Type::I32, |ty, _| Type::array(ty));
    b.define_field(ty, "field", 6, &deep);
    let assembly = Assembly::parse(b.finish().unwrap()).unwrap();
    let error = assembly
        .field(Token::new(Table::Field, 1))
        .unwrap()
        .signature()
        .unwrap_err();
    assert!(error.to_string().contains("nested too deeply"), "{error}");
}

/// Many rows that point at the same large thing: a small file that would take ages to read.
#[test]
fn sharing_large_data_is_limited() {
    const METHODS: usize = 200;
    let mut b = AssemblyBuilder::new("Shared", [1, 0, 0, 0]);
    let ty = b.define_type(&TypeDefinition {
        name: "T",
        ..Default::default()
    });
    let signature = MethodSig::new(false, Type::Void, vec![]);
    for index in 0..=METHODS {
        let name = format!("M{index}");
        let definition = MethodDefinition {
            name: &name,
            flags: 0x16,
            impl_flags: 0,
            signature: &signature,
            params: &[],
        };
        let method = b.define_method(ty, &definition);
        let mut code = Code::new();
        if index == METHODS {
            (0..3 << 20).for_each(|_| _ = code.op(Opcode::Nop));
        }
        b.set_body(method, code.ret(), &[]);
    }
    let mut file = b.finish().unwrap();
    assert!(Assembly::parse(file.clone()).is_ok());

    // Rows are 14 bytes long and start with the address of the code. The first body lies right
    // behind the CLI header, the small ones take two bytes each.
    let first = 0x2048_u32.to_le_bytes();
    let rows = file.windows(4).rposition(|window| window == first).unwrap();
    let last = file[rows + METHODS * 14..][..4].to_owned();
    assert_eq!(last, (0x2048 + 2 * METHODS as u32).to_le_bytes());
    for index in 0..METHODS {
        file[rows + index * 14..][..4].copy_from_slice(&last);
    }
    let error = Assembly::parse(file).err().unwrap().to_string();
    assert!(error.contains("too long in total"), "{error}");

    let mut b = AssemblyBuilder::new("Shared", [1, 0, 0, 0]);
    let ty = b.define_type(&TypeDefinition {
        name: "T",
        ..Default::default()
    });
    let signature = MethodSig::new(false, Type::Void, vec![Type::I32; 100_000]);
    for index in 0..2000 {
        let name = format!("M{index}");
        let definition = MethodDefinition {
            name: &name,
            flags: 0x16,
            impl_flags: 0,
            signature: &signature,
            params: &[],
        };
        b.define_method(ty, &definition);
    }
    let error = Assembly::parse(b.finish().unwrap())
        .err()
        .unwrap()
        .to_string();
    assert!(error.contains("MethodDef is too long in total"), "{error}");
}
