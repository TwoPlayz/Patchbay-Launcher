//! What the compiler does not leave in a DLL: the build of the game it was made for, and which
//! constants of the game were copied into it.
//!
//! The build step adds this as attributes, so that it cannot get lost and needs no other file:
//!
//! ```csharp
//! [assembly: AssemblyMetadata("Patchbay.Build", "0efd7202b22a-e9e01f31ca0a")]
//! [assembly: AssemblyMetadata("Patchbay.Constant",
//!     "{\"type\":\"Ns.Difficulty\",\"member\":\"Expert\",\"value\":\"3\",\"at\":[\"src/Mod.cs\",14,5,14,22]}")]
//! ```

use crate::references::similar_type;
use crate::report::{Place, Report};
use crate::types::short_name;
use crate::world::{BINDINGS, World};
use patchbay_clr::{Constant, Token};
use patchbay_core::diagnostic::{Diagnostic, codes};
use serde::{Deserialize, Serialize};

/// Key of the metadata attribute with [`Build::id`](patchbay_gameapi::Build::id). Appears once.
pub const BUILD_KEY: &str = "Patchbay.Build";
/// Key of the metadata attribute with one [`ConstantUse`] as JSON. Appears once per constant.
pub const CONSTANT_KEY: &str = "Patchbay.Constant";

/// A constant or enum member of `StageTour.dll` that the mod's source code names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConstantUse {
    /// As in metadata: `Ns.Outer+Inner`.
    #[serde(rename = "type")]
    pub ty: String,
    pub member: String,
    /// Written by [`constant_text`]. Absent for `null`.
    pub value: Option<String>,
    /// The first use: file relative to the project with `/`, then line and column (UTF-16, from 1) of
    /// the start and the end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<(String, u32, u32, u32, u32)>,
}

/// The form of a value in a [`ConstantUse`]: numbers in decimal, `char` as its number, `bool` as `true`
/// or `false`, text as it is.
///
/// Fractions are written as the bits of the number (`0x3f800000` for `1f`, sixteen digits for `double`),
/// because languages do not agree on how to print them.
pub fn constant_text(value: &Constant) -> Option<String> {
    Some(match value {
        Constant::Bool(value) => value.to_string(),
        Constant::Char(value) => value.to_string(),
        Constant::I8(value) => value.to_string(),
        Constant::U8(value) => value.to_string(),
        Constant::I16(value) => value.to_string(),
        Constant::U16(value) => value.to_string(),
        Constant::I32(value) => value.to_string(),
        Constant::U32(value) => value.to_string(),
        Constant::I64(value) => value.to_string(),
        Constant::U64(value) => value.to_string(),
        Constant::F32(value) => format!("{:#010x}", value.to_bits()),
        Constant::F64(value) => format!("{:#018x}", value.to_bits()),
        Constant::String(value) => value.clone(),
        Constant::Null => return None,
    })
}

/// What a person wants to see instead of the bits.
fn readable(value: Option<&str>, like: &Constant) -> String {
    let bits = |text: &str| u64::from_str_radix(text.strip_prefix("0x")?, 16).ok();
    match (value, like) {
        (None, _) => "null".to_owned(),
        (Some(text), Constant::F32(_)) => bits(text).map_or(text.to_owned(), |bits| {
            f32::from_bits(bits as u32).to_string()
        }),
        (Some(text), Constant::F64(_)) => {
            bits(text).map_or(text.to_owned(), |bits| f64::from_bits(bits).to_string())
        }
        (Some(text), Constant::String(_)) => format!("\"{text}\""),
        (Some(text), _) => text.to_owned(),
    }
}

/// Compares the record of every DLL with the game.
pub(crate) fn check(world: &World, report: &mut Report) {
    for (index, dll) in world.subject.dlls.iter().enumerate() {
        let place = Place {
            dll: index,
            owner: Token::ASSEMBLY,
            offset: 0,
        };
        let mut build = None;
        let mut constants = Vec::new();
        for attribute in dll.assembly.attributes(Token::ASSEMBLY) {
            let Ok(ty) = attribute.type_name() else {
                continue;
            };
            if !world.is_framework(&ty, "System.Reflection.AssemblyMetadataAttribute") {
                continue;
            }
            let values = attribute
                .values()
                .map(|values| values.positional)
                .unwrap_or_default();
            let (Some(key), value) = (values.first().and_then(|key| key.as_str()), values.get(1))
            else {
                continue;
            };
            let value = value.and_then(|value| value.as_str()).unwrap_or_default();
            match key {
                BUILD_KEY => build = Some(value.to_owned()),
                CONSTANT_KEY => match serde_json::from_str::<ConstantUse>(value) {
                    Ok(constant) => constants.push(constant),
                    Err(error) => report.add(
                        Diagnostic::new(
                            &codes::DLL_UNREADABLE,
                            format!("`{}` has a damaged list of constants: {error}", dll.path),
                        )
                        .help("build the mod again with the current Patchbay SDK"),
                    ),
                },
                _ => {}
            }
        }

        let current = world.game.api().build.id();
        if build.as_ref() == Some(&current) {
            continue;
        }
        let uses_game = dll
            .assembly
            .references()
            .any(|reference| reference.name.eq_ignore_ascii_case(BINDINGS));
        match build {
            Some(build) => report.add(Diagnostic::new(
                &codes::OTHER_BUILD,
                format!(
                    "`{}` was built for the game build {build}, this one is {current}",
                    dll.path
                ),
            )),
            None if uses_game => report.add(
                Diagnostic::new(
                    &codes::OTHER_BUILD,
                    format!(
                        "`{}` does not say for which build of the game it was made",
                        dll.path
                    ),
                )
                .note("constants the compiler copied from the game cannot be compared")
                .help("build it with the Patchbay SDK, which records the build"),
            ),
            None => {}
        }
        for constant in constants {
            if let Some(diagnostic) = compare(world, &constant) {
                report.add_in_file(diagnostic, constant.at.as_ref(), place);
            }
        }
    }
}

fn compare(world: &World, used: &ConstantUse) -> Option<Diagnostic> {
    let bindings = world.game.bindings();
    let short = short_name(&used.ty);
    let Some(ty) = bindings.find_type(&used.ty) else {
        let diagnostic = Diagnostic::new(
            &codes::TYPE_MISSING,
            format!("the game has no type `{}`", used.ty.replace('+', ".")),
        );
        return Some(match similar_type(bindings, &used.ty) {
            Some(similar) => {
                diagnostic.help(format!("did you mean `{}`?", similar.replace('+', ".")))
            }
            None => diagnostic,
        });
    };
    let constants = || {
        ty.fields()
            .filter(|field| matches!(field.constant(), Ok(Some(_))))
    };
    let Some(now) = constants()
        .find(|field| field.name() == used.member)
        .and_then(|field| field.constant().ok()?)
    else {
        let kind = if ty.is_enum() { "member" } else { "constant" };
        return Some(
            Diagnostic::new(
                &codes::MEMBER_MISSING,
                format!("`{short}` has no {kind} `{}`", used.member),
            )
            .suggest(&used.member, constants().map(|field| field.name())),
        );
    };
    let current = constant_text(&now);
    if current == used.value {
        return None;
    }
    let code = if ty.is_enum() {
        &codes::ENUM_VALUE_CHANGED
    } else {
        &codes::CONSTANT_CHANGED
    };
    let message = format!(
        "`{short}.{}` is {} now, the mod was built with {}",
        used.member,
        readable(current.as_deref(), &now),
        readable(used.value.as_deref(), &now)
    );
    Some(Diagnostic::new(code, message).help("run `patchbay bindings` and build the mod again"))
}
