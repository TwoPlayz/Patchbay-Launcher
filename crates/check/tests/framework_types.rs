//! Compares `src/framework_types.txt` with the reference assemblies of the SDK in `.dotnet`.
//!
//! After an update of .NET, write it again with
//! `$env:UPDATE_FRAMEWORK_TYPES=1; cargo test -p patchbay-check --test framework_types`.

use patchbay_clr::{Assembly, Type, TypeDef, TypeName};
use std::collections::BTreeMap;
use std::path::Path;

const INTERFACE: u32 = 0x20;

#[test]
fn the_table_of_dotnet_types_is_current() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let packs = root
        .ancestors()
        .nth(2)
        .unwrap()
        .join(".dotnet/packs/Microsoft.NETCore.App.Ref");
    let pack = std::fs::read_dir(&packs)
        .expect("the SDK in .dotnet")
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut namespaces: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for entry in std::fs::read_dir(pack.join("ref/net10.0")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "dll") {
            continue;
        }
        let assembly = Assembly::parse(std::fs::read(&path).unwrap()).unwrap();
        for ty in assembly.types().filter(is_public) {
            let Some(line) = line(&assembly, &ty) else {
                continue;
            };
            let (namespace, name) = split(ty.full_name());
            namespaces
                .entry(namespace.to_owned())
                .or_default()
                .insert(name.to_owned(), line);
        }
    }
    let mut table = String::new();
    for (namespace, types) in &namespaces {
        table += &format!("[{namespace}]\n");
        types
            .values()
            .for_each(|line| table += &format!("{line}\n"));
    }

    let file = root.join("src/framework_types.txt");
    if std::env::var_os("UPDATE_FRAMEWORK_TYPES").is_some() {
        std::fs::write(file, table).unwrap();
        return;
    }
    let known = std::fs::read_to_string(file).unwrap().replace('\r', "");
    assert!(
        known == table,
        "src/framework_types.txt is outdated, see the top of this test"
    );
}

fn is_public(ty: &TypeDef) -> bool {
    match ty.declaring_type() {
        // Public, or protected.
        Some(outer) => matches!(ty.flags() & 7, 2 | 4 | 7) && is_public(&outer),
        None => ty.flags() & 7 == 1,
    }
}

fn split(full_name: &str) -> (&str, &str) {
    let outer = full_name.split('+').next().unwrap();
    let at = outer.rfind('.').unwrap();
    (&full_name[..at], &full_name[at + 1..])
}

/// The form of `Type.ToString()`, with parameters of the delegate as `!0`.
fn text(ty: &Type<TypeName>) -> String {
    match ty.unmodified() {
        Type::ByRef(target) => text(target) + "&",
        Type::Pointer(target) => text(target) + "*",
        // It takes unsafe code either way.
        Type::FunctionPointer(_) => "System.Void*".to_owned(),
        Type::Array(element) => text(element) + "[]",
        Type::Generic {
            name, arguments, ..
        } => {
            format!(
                "{name}[{}]",
                arguments.iter().map(text).collect::<Vec<_>>().join(",")
            )
        }
        Type::TypeParam(index) => format!("!{index}"),
        Type::Class(name) | Type::Value(name) => name.to_string(),
        Type::Void => "System.Void".to_owned(),
        Type::Bool => "System.Boolean".to_owned(),
        Type::U8 => "System.Byte".to_owned(),
        Type::I32 => "System.Int32".to_owned(),
        Type::U32 => "System.UInt32".to_owned(),
        Type::I64 => "System.Int64".to_owned(),
        Type::U64 => "System.UInt64".to_owned(),
        Type::IntPtr => "System.IntPtr".to_owned(),
        Type::String => "System.String".to_owned(),
        Type::Object => "System.Object".to_owned(),
        other => panic!("add {other:?} here"),
    }
}

fn line(assembly: &Assembly, ty: &TypeDef) -> Option<String> {
    let name = split(ty.full_name()).1;
    if let Some(number) = ty.enum_type() {
        let size = match number {
            Type::I8 | Type::U8 => 1,
            Type::I16 | Type::U16 => 2,
            Type::I64 | Type::U64 => 8,
            _ => 4,
        };
        return Some(format!("e{size}{name}"));
    }
    if ty.is_value_type() {
        let is_ref = ty.attributes().any(|attribute| {
            attribute
                .type_name()
                .unwrap()
                .name
                .ends_with(".IsByRefLikeAttribute")
        });
        return Some(format!("{}{name}", if is_ref { "r" } else { "s" }));
    }
    if ty.flags() & INTERFACE != 0 {
        return Some(format!("i{name}"));
    }
    let base = ty
        .base()
        .and_then(|token| assembly.resolve_type(token).ok());
    let base = base
        .as_ref()
        .and_then(|base| base.name())
        .map_or("System.Object", |name| &name.name);
    Some(match base {
        "System.MulticastDelegate" => {
            let invoke = ty
                .methods()
                .find(|method| method.name() == "Invoke")
                .unwrap();
            let signature = assembly.name_method(&invoke.signature().unwrap());
            let types: Vec<String> = [&signature.ret]
                .into_iter()
                .chain(&signature.params)
                .map(text)
                .collect();
            format!("d{name} {}", types.join(";"))
        }
        "System.Object" => format!("c{name}"),
        base => format!("c{name} {base}"),
    })
}
