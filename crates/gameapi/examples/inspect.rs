//! Looks into a game index.
//!
//! ```text
//! cargo run -p patchbay-gameapi --example inspect -- game.pbapi
//! cargo run -p patchbay-gameapi --example inspect -- game.pbapi Some.Namespace.Outer+Inner
//! ```

use patchbay_gameapi::{Constant, GameApi, Lookup, MethodDef, TypeId, TypeKind};
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let (path, name) = match arguments.as_slice() {
        [path] => (path, None),
        [path, name] => (path, Some(name)),
        _ => {
            eprintln!("usage: inspect <index.pbapi> [full type name]");
            return ExitCode::FAILURE;
        }
    };
    let api = match GameApi::read(Path::new(path)) {
        Ok(api) => api,
        Err(error) => {
            eprintln!("{path}: {error}");
            return ExitCode::FAILURE;
        }
    };
    let Some(name) = name else {
        print_statistics(&api);
        return ExitCode::SUCCESS;
    };
    let lookup = Lookup::new(&api);
    let found = lookup.types(name);
    for &id in found {
        print_type(&api, id);
    }
    if !found.is_empty() {
        return ExitCode::SUCCESS;
    }
    eprintln!("the index has no type `{name}`");
    let wanted = name.to_lowercase();
    let mut similar: Vec<_> = lookup
        .names()
        .filter(|name| name.to_lowercase().contains(&wanted))
        .collect();
    similar.sort_unstable();
    for name in similar.iter().take(20) {
        eprintln!("  similar: {name}");
    }
    ExitCode::FAILURE
}

fn print_statistics(api: &GameApi) {
    let methods = || api.types.iter().flat_map(|def| &def.methods);
    let kinds = |kind| api.types.iter().filter(|def| def.kind == kind).count();
    let with_code = methods().filter(|method| method.rva != 0).count();
    let shared = methods().filter(|method| method.sharers > 1).count();
    println!(
        "build          {} (Unity {})",
        api.build.id(),
        api.build.unity
    );
    println!("GameAssembly   {}", api.build.game_assembly);
    println!("metadata       {}", api.build.metadata);
    println!("assemblies     {}", api.assemblies.len());
    println!(
        "types          {} ({} classes, {} structs, {} enums, {} interfaces, {} delegates)",
        api.types.len(),
        kinds(TypeKind::Class),
        kinds(TypeKind::Struct),
        kinds(TypeKind::Enum),
        kinds(TypeKind::Interface),
        kinds(TypeKind::Delegate),
    );
    println!(
        "fields         {}",
        api.types.iter().map(|def| def.fields.len()).sum::<usize>()
    );
    println!(
        "methods        {} ({with_code} with code, {shared} of them share it)",
        methods().count()
    );
    println!(
        "properties     {}",
        api.types
            .iter()
            .map(|def| def.properties.len())
            .sum::<usize>()
    );
    println!(
        "events         {}",
        api.types.iter().map(|def| def.events.len()).sum::<usize>()
    );
    println!("signatures     {}", api.signatures.len());
    println!("strings        {}", api.strings.len());
}

fn print_type(api: &GameApi, id: TypeId) {
    let def = api.ty(id);
    let sig = |sig| api.display_sig(sig, Some(id), None);
    let name_of = |method: Option<u32>| {
        method.map_or("-", |method| api.text(def.methods[method as usize].name))
    };
    println!(
        "{:?} {} in {}",
        def.kind,
        api.full_name(id),
        api.assembly_name(id)
    );
    println!(
        "  position {} in its assembly, flags {:#x}, size {}",
        def.index, def.flags, def.size
    );
    if !def.generics.is_empty() {
        println!("  generic <{}>", names(api, &def.generics));
    }
    if let Some(parent) = def.parent {
        println!("  extends {}", sig(parent));
    }
    for &interface in &def.interfaces {
        println!("  implements {}", sig(interface));
    }
    for (index, field) in def.fields.iter().enumerate() {
        let modifier = if field.is_static() && !field.is_literal() {
            "static "
        } else {
            ""
        };
        let place = match &field.constant {
            None if field.offset < 0 => String::new(),
            None => format!(" at {:#x}", field.offset),
            Some(Constant::Int(value)) => format!(" = {value}"),
            Some(Constant::UInt(value)) => format!(" = {value}"),
            Some(Constant::Float(value)) => format!(" = {value}"),
            Some(Constant::Text(text)) => format!(" = {:?}", api.text(*text)),
            Some(Constant::Null) => " = null".to_owned(),
        };
        println!(
            "  field {index}: {modifier}{} {}{place}",
            sig(field.ty),
            api.text(field.name)
        );
    }
    for (index, method) in def.methods.iter().enumerate() {
        println!(
            "  method {index}: {}{}",
            api.display_method(id, method),
            code(api, method)
        );
    }
    for property in &def.properties {
        let name = api.text(property.name);
        println!(
            "  property {name}: {}, {}",
            name_of(property.getter),
            name_of(property.setter)
        );
    }
    for event in &def.events {
        let name = api.text(event.name);
        println!(
            "  event {name}: {}, {}",
            name_of(event.add),
            name_of(event.remove)
        );
    }
}

fn names(api: &GameApi, ids: &[u32]) -> String {
    ids.iter()
        .map(|&id| api.text(id))
        .collect::<Vec<_>>()
        .join(", ")
}

fn code(api: &GameApi, method: &MethodDef) -> String {
    let mut text = String::new();
    if !method.generics.is_empty() {
        text += &format!("  generic <{}>", names(api, &method.generics));
    }
    if method.is_static() {
        text += "  static";
    }
    match method.sharers {
        0 => text += "  no code",
        1 => text += &format!("  at {:#x}", method.rva),
        sharers => text += &format!("  at {:#x}, shared by {sharers}", method.rva),
    }
    text
}
