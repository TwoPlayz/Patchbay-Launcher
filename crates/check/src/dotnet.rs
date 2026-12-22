//! What the types of .NET are: classes, structs, enums and what they derive from.
//!
//! The checker has no .NET at hand when it runs, only this table with the public types of .NET 10. The
//! test `framework_types` makes it from the reference assemblies and complains when it is outdated.

use crate::types::{Ty, from_text, primitive};
use patchbay_clr::{ReflectionName, Type, TypeName};
use std::collections::HashMap;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// With its base, absent if that is `System.Object`.
    Class(Option<&'static str>),
    Struct,
    /// `ref struct`
    RefStruct,
    /// With the size of its number in bytes.
    Enum(i64),
    Interface,
    /// With its result and parameters, separated by `;`.
    Delegate(&'static str),
}

/// Lines like `[System.IO]`, then `cFileStream System.IO.Stream`, `sPoint`, `rSpan`, `e4FileMode`, `iDisposable`,
/// ``dAction`1 System.Void;!0``.
const TYPES: &str = include_str!("framework_types.txt");

static TABLE: LazyLock<HashMap<String, Kind>> = LazyLock::new(|| {
    let mut table = HashMap::new();
    let mut namespace = "";
    for line in TYPES.lines() {
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            namespace = name;
            continue;
        }
        let (kind, rest) = line.split_at(1);
        let (name, kind) = match kind {
            "c" => match rest.split_once(' ') {
                Some((name, base)) => (name, Kind::Class(Some(base))),
                None => (rest, Kind::Class(None)),
            },
            "s" => (rest, Kind::Struct),
            "r" => (rest, Kind::RefStruct),
            "i" => (rest, Kind::Interface),
            "d" => rest
                .split_once(' ')
                .map(|(name, types)| (name, Kind::Delegate(types)))
                .unwrap_or((rest, Kind::Delegate(""))),
            _ => (&rest[1..], Kind::Enum(rest[..1].parse().unwrap_or(4))),
        };
        table.insert(format!("{namespace}.{name}"), kind);
    }
    table
});

/// Result and parameters of a delegate, with its type parameters in them.
pub fn delegate(full_name: &str) -> Option<(Ty, Vec<Ty>)> {
    let Some(Kind::Delegate(types)) = find(full_name) else {
        return None;
    };
    let named = |name: &TypeName| match name
        .name
        .strip_prefix('!')
        .and_then(|index| index.parse().ok())
    {
        Some(index) => Type::TypeParam(index),
        None => primitive(&name.name).unwrap_or(Type::Class(name.clone())),
    };
    let mut types = types
        .split(';')
        .map(|text| from_text(&ReflectionName::parse(text).ok()?, &named));
    Some((types.next()??, types.collect::<Option<_>>()?))
}

/// `None` for types that are not public or not part of .NET 10.
pub fn find(full_name: &str) -> Option<Kind> {
    TABLE.get(full_name).copied()
}

/// The classes a class derives from, itself first, without `System.Object`.
pub fn bases(full_name: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(full_name), |name| match find(name)? {
        Kind::Class(base) => base,
        Kind::Delegate(_) => Some("System.MulticastDelegate"),
        _ => None,
    })
    // The table comes from real assemblies, which have no circles; a limit costs nothing.
    .take(32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_knows_common_types() {
        assert_eq!(find("System.DayOfWeek"), Some(Kind::Enum(4)));
        assert_eq!(find("System.Guid"), Some(Kind::Struct));
        assert_eq!(find("System.Span`1"), Some(Kind::RefStruct));
        assert_eq!(find("System.IDisposable"), Some(Kind::Interface));
        assert_eq!(
            find("System.Action`1"),
            Some(Kind::Delegate("System.Void;!0"))
        );
        assert_eq!(
            find("System.Collections.Generic.List`1+Enumerator"),
            Some(Kind::Struct)
        );
        assert_eq!(find("System.Nope"), None);
        let bases: Vec<_> = bases("System.ArgumentNullException").collect();
        assert_eq!(
            bases,
            [
                "System.ArgumentNullException",
                "System.ArgumentException",
                "System.SystemException",
                "System.Exception"
            ]
        );
        let list = Type::Generic {
            value_type: false,
            name: TypeName::new("", "System.ReadOnlySpan`1"),
            arguments: vec![Type::TypeParam(0)],
        };
        assert_eq!(
            delegate("System.Buffers.ReadOnlySpanAction`2"),
            Some((Type::Void, vec![list, Type::TypeParam(1)]))
        );
        let broken: Vec<_> = TABLE
            .iter()
            .filter(|(name, kind)| matches!(kind, Kind::Delegate(_)) && delegate(name).is_none())
            .collect();
        assert!(broken.is_empty(), "{broken:?}");
        assert_eq!(
            super::bases("System.Action").last(),
            Some("System.Delegate")
        );
    }
}
