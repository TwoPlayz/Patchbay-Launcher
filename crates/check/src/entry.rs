//! Can the DLLs be loaded, and does the mod start in the right way?

use crate::report::{Place, Report};
use crate::types::short_name;
use crate::world::{Origin, Resolved, World};
use patchbay_clr::{Assembly, Operand, Table, Token, Type, TypeDef, TypeName};
use patchbay_core::diagnostic::{Diagnostic, codes};
use std::collections::HashSet;

/// The .NET version Patchbay brings.
const DOTNET: u16 = 10;
const ABSTRACT: u32 = 0x80;

/// Names, version and machine code. Without problems here, the rest can rely on every DLL being what it
/// is called.
pub fn check_dlls(world: &World, report: &mut Report) {
    for (index, dll) in world.subject.dlls.iter().enumerate() {
        let (path, assembly, file) = (&dll.path, &dll.assembly, dll.file_name());
        if let Some(reason) = assembly.native_code() {
            let message = format!("`{path}` contains native code: {reason}");
            report.add(
                Diagnostic::new(&codes::NATIVE_CODE, message)
                    .help("build it as AnyCPU, without ReadyToRun or C++/CLI"),
            );
        }
        for name in HashSet::from([file, assembly.name()]) {
            let owner = match world.origin(name) {
                Origin::Own(first) if std::ptr::eq(first, assembly) => continue,
                Origin::Own(_) => "another DLL of this mod",
                Origin::Framework => "a part of .NET",
                Origin::Game(_) => "the bindings of the game",
                Origin::Patchbay(_) | Origin::Runtime => "a part of Patchbay",
                Origin::Dependency(_) | Origin::Undeclared(_) | Origin::Missing => continue,
            };
            let message = format!("`{path}` is called `{name}`, like {owner}");
            report.add(
                Diagnostic::new(&codes::ASSEMBLY_NAME, message)
                    .help("set another <AssemblyName>, for example AuthorName.ModName"),
            );
        }
        if !file.eq_ignore_ascii_case(assembly.name()) {
            let message = format!(
                "`{path}` contains the assembly `{}`, so it will not be found",
                assembly.name()
            );
            report.add(
                Diagnostic::new(&codes::REFERENCE_MISSING, message)
                    .help(format!("rename it to `{}.dll`", assembly.name())),
            );
        }
        let newest = assembly.references().find(|reference| {
            matches!(reference.name, "System.Runtime" | "System.Private.CoreLib")
                && reference.version[0] > DOTNET
        });
        if let Some(reference) = newest {
            let message = format!(
                "`{path}` was built for .NET {}, the game has .NET {DOTNET}",
                reference.version[0]
            );
            report.add(
                Diagnostic::new(&codes::TARGET_FRAMEWORK, message).help(format!(
                    "set <TargetFramework>net{DOTNET}.0</TargetFramework> and build again"
                )),
            );
        }
        check_early_code(world, index, assembly, report);
    }
}

/// Code of the module itself runs while the DLL is being loaded.
fn check_early_code(world: &World, dll: usize, assembly: &Assembly, report: &mut Report) {
    let Some(start) = assembly
        .types()
        .find(|ty| ty.full_name() == "<Module>")
        .and_then(|module| module.methods().find(|method| method.name() == ".cctor"))
    else {
        return;
    };
    let mut open = vec![start.token()];
    let mut seen = HashSet::from([start.token()]);
    while let Some(token) = open.pop() {
        let Some(method) = assembly.method(token) else {
            continue;
        };
        let Ok(Some(body)) = method.body() else {
            continue;
        };
        for instruction in &body.instructions {
            let Operand::Token(token) = instruction.operand else {
                continue;
            };
            if !matches!(
                token.table(),
                Some(Table::MethodDef | Table::Field | Table::MemberRef | Table::MethodSpec)
            ) {
                continue;
            }
            let Ok(member) = assembly.resolve_member(token) else {
                continue;
            };
            let Some(name) = member.declaring_name() else {
                continue;
            };
            match world.resolve(name) {
                Resolved::Defined(Origin::Game(_), _) => {
                    let place = Place {
                        dll,
                        owner: method.token(),
                        offset: instruction.offset,
                    };
                    let message = format!(
                        "`{}` is used while the DLL is being loaded",
                        short_name(&name.name)
                    );
                    let problem = Diagnostic::new(&codes::EARLY_CODE, message)
                        .help("remove the module initialiser and do this in OnLoad");
                    report.add_at(problem, &[place]);
                    return;
                }
                Resolved::Defined(Origin::Own(own), ty) if std::ptr::eq(own, assembly) => {
                    // Using a type runs its static constructor.
                    let called = ty
                        .methods()
                        .filter(|method| method.name() == member.name || method.name() == ".cctor");
                    open.extend(
                        called
                            .map(|method| method.token())
                            .filter(|token| seen.insert(*token)),
                    );
                }
                _ => {}
            }
        }
    }
}

/// There has to be exactly one class to start.
pub fn check_mod_class(world: &World, report: &mut Report) {
    let Some(main) = world.subject.dlls.first() else {
        return;
    };
    let assembly = &main.assembly;
    let derives = |ty: &TypeDef| {
        let own = Type::Class(TypeName::new(assembly.name(), ty.full_name()));
        let bases = world.bases(&own);
        bases.iter().skip(1).any(|base| {
            base.name()
                .is_some_and(|name| world.is_patchbay(name, "Patchbay.Mod"))
        })
    };
    let found: Vec<TypeDef> = assembly
        .types()
        .filter(|ty| ty.flags() & ABSTRACT == 0 && derives(ty))
        .collect();
    let place = |ty: &TypeDef| Place {
        dll: 0,
        owner: ty.token(),
        offset: 0,
    };
    let [ty] = found[..] else {
        if found.is_empty() {
            let message = format!("`{}` has no class that derives from Mod", main.path);
            report.add(Diagnostic::new(&codes::MOD_CLASS_MISSING, message).help(
                "add `public sealed class MyMod : Mod { protected override void OnLoad() { } }`",
            ));
        } else {
            let names: Vec<String> = found
                .iter()
                .map(|ty| format!("`{}`", short_name(ty.full_name())))
                .collect();
            let message = format!(
                "{} classes derive from Mod: {}",
                found.len(),
                names.join(", ")
            );
            let places: Vec<Place> = found.iter().map(place).collect();
            let problem = Diagnostic::new(&codes::MOD_CLASS_SEVERAL, message)
                .help("keep one of them and make the others ordinary classes");
            report.add_at(problem, &places);
        }
        return;
    };
    let name = short_name(ty.full_name());
    let has_constructor = ty.methods().any(|method| {
        method.name() == ".ctor"
            && method.flags() & 7 == 6
            && method
                .signature()
                .is_ok_and(|signature| signature.params.is_empty())
    });
    let mut is_public = ty.flags() & 7 == 1 || ty.flags() & 7 == 2;
    let mut outer = ty.declaring_type();
    while let Some(ty) = outer {
        is_public &= matches!(ty.flags() & 7, 1 | 2);
        outer = ty.declaring_type();
    }
    let problem = if !is_public {
        "is not public"
    } else if assembly.generic_params(ty.token()).next().is_some() {
        "is generic"
    } else if !has_constructor {
        "has no public constructor without parameters"
    } else {
        return;
    };
    let diagnostic = Diagnostic::new(
        &codes::MOD_CLASS_UNUSABLE,
        format!("the mod class `{name}` {problem}"),
    )
    .help(format!(
        "declare it as `public sealed class {name} : Mod` and do the work in OnLoad"
    ));
    report.add_at(diagnostic, &[place(&ty)]);
}

/// A DLL the metadata of which cannot be followed cannot be judged.
pub fn unreadable(place: Place, error: &patchbay_clr::Error, report: &mut Report) {
    debug_assert!(place.owner != Token(0));
    let diagnostic = Diagnostic::new(
        &codes::DLL_UNREADABLE,
        format!("{} cannot be read: {error}", report.describe(place)),
    )
    .help("use the DLL as the C# compiler produced it, without an obfuscator");
    report.add(diagnostic);
}
