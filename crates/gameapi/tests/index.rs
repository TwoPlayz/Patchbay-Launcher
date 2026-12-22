//! The file format and the readable names, tried on a small made-up game.

use patchbay_gameapi::{
    Assembly, Build, Constant, EventDef, FieldDef, GameApi, Lookup, MethodDef, Param, PropertyDef,
    ReadError, TypeDef, TypeKind, TypeSig,
};

/// Builds an index with names instead of numbers.
struct Game(GameApi);

impl Game {
    fn text(&mut self, text: &str) -> u32 {
        position(&mut self.0.strings, text.to_owned())
    }

    fn sig(&mut self, sig: TypeSig) -> u32 {
        position(&mut self.0.signatures, sig)
    }

    fn ty(
        &mut self,
        declaring: Option<u32>,
        namespace: &str,
        name: &str,
        generics: &[&str],
    ) -> u32 {
        let def = TypeDef {
            assembly: 0,
            index: self.0.types.len() as u32,
            namespace: self.text(namespace),
            name: self.text(name),
            declaring,
            parent: None,
            interfaces: Vec::new(),
            flags: 1,
            kind: TypeKind::Class,
            generics: generics.iter().map(|name| self.text(name)).collect(),
            size: 0,
            fields: Vec::new(),
            methods: Vec::new(),
            properties: Vec::new(),
            events: Vec::new(),
        };
        self.0.types.push(def);
        self.0.assemblies[0].type_count += 1;
        self.0.types.len() as u32 - 1
    }

    fn method(
        &mut self,
        name: &str,
        generics: &[&str],
        ret: TypeSig,
        params: &[(u32, &str, u16)],
    ) -> MethodDef {
        MethodDef {
            name: self.text(name),
            params: params
                .iter()
                .map(|&(ty, name, flags)| Param {
                    name: self.text(name),
                    ty,
                    flags,
                })
                .collect(),
            ret: self.sig(ret),
            flags: 0,
            impl_flags: 0,
            generics: generics.iter().map(|name| self.text(name)).collect(),
            rva: 0x1000,
            sharers: 1,
        }
    }
}

fn position<T: PartialEq>(list: &mut Vec<T>, item: T) -> u32 {
    list.iter()
        .position(|other| *other == item)
        .unwrap_or_else(|| {
            list.push(item);
            list.len() - 1
        }) as u32
}

const OUTER: u32 = 0;
const INNER: u32 = 1;
const SONG: u32 = 2;

/// ``Game.Map`2`` with the nested ``Entry`1``, and `Song` without a namespace.
fn sample() -> GameApi {
    let mut game = Game(GameApi {
        build: Build {
            game_assembly: "0123456789abcdef".repeat(4),
            metadata: "fedcba9876543210".repeat(4),
            unity: "6000.3.19f1".into(),
        },
        strings: vec!["Game".into()],
        signatures: Vec::new(),
        assemblies: vec![Assembly {
            name: 0,
            first_type: 0,
            type_count: 0,
        }],
        types: Vec::new(),
    });
    assert_eq!(game.ty(None, "Game", "Map`2", &["TKey", "TValue"]), OUTER);
    assert_eq!(
        game.ty(Some(OUTER), "", "Entry`1", &["TKey", "TValue", "TKey"]),
        INNER
    );
    assert_eq!(game.ty(None, "", "Song", &[]), SONG);

    let int = game.sig(TypeSig::I32);
    let song = game.sig(TypeSig::Named(SONG));
    let own = game.sig(TypeSig::MethodParam(0));
    let value = game.sig(TypeSig::TypeParam(1));
    let list = game.sig(TypeSig::Array(own));
    let grid = game.sig(TypeSig::MultiArray(int, 3));
    let entry = game.sig(TypeSig::Generic(INNER, vec![int, song, value]));
    let out = game.sig(TypeSig::ByRef(entry));
    let reference = game.sig(TypeSig::ByRef(value));
    let pointer = game.sig(TypeSig::Pointer(int));
    let find = game.method(
        "Find",
        &["TMethod"],
        TypeSig::Void,
        &[
            (list, "items", 0),
            (grid, "grid", 0),
            (out, "found", 2),
            (reference, "from", 1),
            (reference, "both", 0),
        ],
    );
    let get = game.method("get_Count", &[], TypeSig::I32, &[(pointer, "p", 0)]);

    let [count, limit, title, changed] =
        ["Count", "Limit", "Größe\0\u{1f3b8}", "Changed"].map(|text| game.text(text));
    let map = &mut game.0.types[OUTER as usize];
    map.methods = vec![find, get];
    map.properties = vec![PropertyDef {
        name: count,
        getter: Some(1),
        setter: None,
    }];
    map.events = vec![EventDef {
        name: changed,
        add: Some(0),
        remove: Some(0),
    }];
    map.parent = Some(song);
    map.interfaces = vec![entry];
    let constant = |constant| FieldDef {
        name: limit,
        ty: int,
        flags: 0x50,
        offset: -1,
        constant,
    };
    map.fields = [
        Constant::Int(i64::MIN),
        Constant::UInt(u64::MAX),
        Constant::Float(-0.5),
        Constant::Text(title),
        Constant::Null,
    ]
    .map(|value| constant(Some(value)))
    .into();
    map.fields.push(constant(None));
    game.0
}

#[test]
fn survives_the_file() {
    let api = sample();
    let folder = std::env::temp_dir().join(format!("patchbay-gameapi-{}", std::process::id()));
    let path = folder.join("deep/index.pbapi");
    api.write(&path).unwrap();
    api.write(&path).expect("an old index is replaced");
    let read = GameApi::read(&path);
    let files = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(read.unwrap(), api);
    assert_eq!(files, 1, "no partial file is left behind");
}

#[test]
fn a_missing_file_says_so() {
    let error = GameApi::read("does/not/exist.pbapi".as_ref()).unwrap_err();
    assert!(matches!(error, ReadError::Io(_)), "{error}");
}

#[test]
fn every_changed_byte_is_noticed_or_harmless() {
    let api = sample();
    let bytes = api.to_bytes();
    for at in 0..bytes.len() {
        for bit in [0x01, 0x80] {
            let mut damaged = bytes.clone();
            damaged[at] ^= bit;
            let result = GameApi::from_bytes(&damaged);
            match at {
                0..5 => assert!(matches!(result, Err(ReadError::NotAnIndex)), "byte {at}"),
                5 => assert!(
                    matches!(result, Err(ReadError::OtherVersion(_))),
                    "byte {at}"
                ),
                // The compressed data ends with a few unused bits. They may have any value.
                _ => match result {
                    Err(error) => {
                        assert!(matches!(error, ReadError::Damaged), "byte {at}: {error}")
                    }
                    Ok(read) => assert_eq!(read, api, "byte {at} bit {bit:#x}"),
                },
            }
        }
    }
}

#[test]
fn every_shortened_file_is_noticed() {
    let bytes = sample().to_bytes();
    for len in 0..bytes.len() {
        assert!(
            GameApi::from_bytes(&bytes[..len]).is_err(),
            "{len} of {} bytes",
            bytes.len()
        );
    }
}

/// The rest of the workspace indexes without checks, so a well-formed file with a wrong id must
/// not get through.
#[test]
fn ids_that_point_nowhere_are_refused() {
    type Damage = fn(&mut GameApi);
    let damages: [(&str, Damage); 16] = [
        ("hash", |api| api.build.metadata = "zz".repeat(32)),
        ("short hash", |api| api.build.game_assembly.truncate(8)),
        ("assembly name", |api| api.assemblies[0].name = 999),
        ("assembly range", |api| api.assemblies[0].type_count = 4),
        ("assembly overflow", |api| {
            api.assemblies[0].first_type = u32::MAX
        }),
        ("assembly of a type", |api| api.types[0].assembly = 1),
        ("type name", |api| api.types[0].name = 999),
        ("parent", |api| api.types[0].parent = Some(999)),
        ("own declaring type", |api| api.types[0].declaring = Some(0)),
        ("circular declaring types", |api| {
            api.types[0].declaring = Some(INNER)
        }),
        ("field type", |api| api.types[0].fields[0].ty = 999),
        ("constant text", |api| {
            api.types[0].fields[3].constant = Some(Constant::Text(999))
        }),
        ("parameter", |api| {
            api.types[0].methods[0].params[0].ty = 999
        }),
        ("getter", |api| api.types[0].properties[0].getter = Some(2)),
        ("signature that contains itself", |api| {
            let id = api.signatures.len() as u32;
            api.signatures.push(TypeSig::Array(id));
        }),
        ("signature of a missing type", |api| {
            api.signatures.push(TypeSig::Named(3))
        }),
    ];
    assert!(GameApi::from_bytes(&sample().to_bytes()).is_ok());
    for (what, damage) in damages {
        let mut api = sample();
        damage(&mut api);
        let result = GameApi::from_bytes(&api.to_bytes());
        assert!(matches!(result, Err(ReadError::Damaged)), "{what}");
    }
}

#[test]
fn nested_types_may_come_first() {
    let mut api = sample();
    api.types.push(api.types[SONG as usize].clone());
    api.types[SONG as usize].declaring = Some(3);
    api.assemblies[0].type_count += 1;
    let api = GameApi::from_bytes(&api.to_bytes()).unwrap();
    assert_eq!(api.full_name(SONG), "Song+Song");
}

#[test]
fn types_are_found_by_full_name() {
    let api = sample();
    let lookup = Lookup::new(&api);
    assert_eq!(lookup.types("Game.Map`2+Entry`1"), [INNER]);
    assert_eq!(lookup.types("Song"), [SONG]);
    assert_eq!(lookup.type_in("Game", "Game.Map`2"), Some(OUTER));
    assert_eq!(lookup.type_in("Other", "Game.Map`2"), None);
    assert!(lookup.types("Entry`1").is_empty());
}

#[test]
fn signatures_read_like_c_sharp() {
    let api = sample();
    let [find, get] = api.ty(OUTER).methods.as_slice() else {
        panic!()
    };
    assert_eq!(
        api.display_method(OUTER, find),
        "void Find(TMethod[] items, int[,,] grid, out Map<int, Song>.Entry<TValue> found, \
         in TValue from, ref TValue both)"
    );
    assert_eq!(api.display_method(OUTER, get), "int get_Count(int* p)");
    // Without an owner the parameters have no names.
    let items = find.params[0].ty;
    assert_eq!(api.display_sig(items, None, None), "!!0[]");
    assert_eq!(api.display_sig(find.params[4].ty, None, None), "ref !1");
}

#[test]
fn builds_have_a_short_name() {
    assert_eq!(sample().build.id(), "0123456789ab-fedcba987654");
}
