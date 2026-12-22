//! What things are called in C#, and which types get no name at all.

use patchbay_clr::{Constant, Value};
use patchbay_gameapi::{GameApi, TypeId};
use std::collections::HashSet;

/// Assemblies mods have no business with: accounts and stores, crash reports, network and
/// cryptography. A name stands for every assembly that starts with it.
const LEFT_OUT_ASSEMBLIES: [&str; 10] = [
    "BouncyCastle.",
    "Common.Integration.Sentry",
    "Cysharp.Net.Http.",
    "Facepunch.Steamworks",
    "Mono.Security",
    "Sentry",
    "System.Net.Http",
    "Unity.Microsoft.GDK",
    "UnityEngine.UnityWebRequest",
    "io.sentry.",
];

/// The native functions that decrypt the songs. They sit in an assembly mods need.
const LEFT_OUT_TYPE: &str = "RebirthClient.Common.Song.AssetLoading";

/// Whether the bindings do without this type. Types nested in it are not needed either.
pub fn is_left_out(api: &GameApi, id: TypeId) -> bool {
    let def = api.ty(id);
    if let Some(outer) = def.declaring {
        return is_left_out(api, outer);
    }
    let assembly = api.assembly_name(id);
    LEFT_OUT_ASSEMBLIES.iter().any(|start| assembly.starts_with(start))
        // The compiler's own: code outside of any type, and the content of constant arrays.
        || matches!(api.text(def.name), "<Module>" | "<PrivateImplementationDetails>")
        || api.full_name(id) == LEFT_OUT_TYPE
}

/// The name with everything C# cannot spell replaced by `_`.
pub fn identifier(name: &str) -> String {
    let allowed = |char: char| char == '_' || char.is_ascii_digit() || char.is_alphabetic();
    let mut clean: String = name
        .chars()
        .map(|char| if allowed(char) { char } else { '_' })
        .collect();
    if clean
        .chars()
        .next()
        .is_none_or(|first| first.is_ascii_digit())
    {
        clean.insert(0, '_');
    }
    clean
}

/// Namespaces of .NET itself get a prefix, so that `System.String` is never the game's.
pub fn namespace(original: &str) -> String {
    if original.is_empty() {
        return String::new();
    }
    let clean = original
        .split('.')
        .map(identifier)
        .collect::<Vec<_>>()
        .join(".");
    let first = clean.split('.').next().unwrap_or_default();
    if matches!(first, "System" | "Microsoft" | "Mono") {
        format!("Il2Cpp{clean}")
    } else {
        clean
    }
}

/// The first of `name`, `name_2`, `name_3`... that `take` accepts.
pub fn unique(name: String, mut take: impl FnMut(&str) -> bool) -> String {
    if take(&name) {
        return name;
    }
    (2..)
        .map(|number| format!("{name}_{number}"))
        .find(|name| take(name))
        .expect("numbers do not run out")
}

/// What the C# compiler calls a type with `count` generic parameters of its own in the file.
pub fn with_arity(name: &str, count: usize) -> String {
    if count == 0 {
        name.to_owned()
    } else {
        format!("{name}`{count}")
    }
}

/// Names of parameters or generic parameters, in their order. Some the C# compiler adds have none.
pub fn parameters<'a>(originals: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut taken = HashSet::new();
    originals
        .enumerate()
        .map(|(index, name)| {
            let name = if name.is_empty() {
                format!("param_{index}")
            } else {
                identifier(name)
            };
            unique(name, |name| taken.insert(name.to_owned()))
        })
        .collect()
}

/// An `int` argument of an attribute.
pub fn int_value(value: u32) -> Value {
    Value::Constant(Constant::I32(value as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_identifiers() {
        for (original, clean) in [
            ("FinishSong", "FinishSong"),
            ("List`1", "List_1"),
            ("<Start>d__192", "_Start_d__192"),
            ("System.IDisposable.Dispose", "System_IDisposable_Dispose"),
            ("<Add>g__Local|3_0", "_Add_g__Local_3_0"),
            (".cctor", "_cctor"),
            ("3D", "_3D"),
            ("", "_"),
            ("Größe", "Größe"),
            ("CS$<>8__locals2", "CS___8__locals2"),
        ] {
            assert_eq!(identifier(original), clean);
        }
    }

    #[test]
    fn only_namespaces_of_dotnet_get_a_prefix() {
        for (original, mapped) in [
            ("", ""),
            ("System", "Il2CppSystem"),
            (
                "System.Collections.Generic",
                "Il2CppSystem.Collections.Generic",
            ),
            ("Microsoft.Win32", "Il2CppMicrosoft.Win32"),
            ("Mono.Math", "Il2CppMono.Math"),
            ("SystemX", "SystemX"),
            ("Unity.System", "Unity.System"),
        ] {
            assert_eq!(namespace(original), mapped);
        }
    }

    #[test]
    fn taken_names_are_numbered() {
        let names = parameters(["value", "", "value", "value_2", ""].into_iter());
        assert_eq!(
            names,
            ["value", "param_1", "value_2", "value_2_2", "param_4"]
        );
    }
}
