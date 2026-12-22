//! A made-up game. Its first two assemblies are the ones `managed/Patchbay.Tests` plays in
//! `FakeGame.cs`: same positions, names and signatures, so the runtime can call them through
//! generated bindings. The others hold what is awkward to translate.

use patchbay_gameapi::{
    Assembly, Build, Constant, EventDef, FieldDef, GameApi, MethodDef, Param, PropertyDef, SigId,
    TypeDef, TypeId, TypeKind, TypeSig,
};

pub const STATIC: u16 = 0x10;
const VIRTUAL: u16 = 0x40;
const LITERAL: u16 = 0x8050;
const PUBLIC: u16 = 6;
const ABSTRACT: u32 = 0x80;
const IN: u16 = 1;
const OUT: u16 = 2;

struct Game(GameApi);

impl Game {
    fn text(&mut self, text: &str) -> u32 {
        let strings = &mut self.0.strings;
        strings
            .iter()
            .position(|known| known == text)
            .unwrap_or_else(|| {
                strings.push(text.to_owned());
                strings.len() - 1
            }) as u32
    }

    fn sig(&mut self, sig: TypeSig) -> SigId {
        let signatures = &mut self.0.signatures;
        signatures
            .iter()
            .position(|known| *known == sig)
            .unwrap_or_else(|| {
                signatures.push(sig);
                signatures.len() - 1
            }) as SigId
    }

    fn by_ref(&mut self, target: TypeSig) -> TypeSig {
        TypeSig::ByRef(self.sig(target))
    }

    fn generic(&mut self, id: TypeId, arguments: &[TypeSig]) -> TypeSig {
        TypeSig::Generic(
            id,
            arguments
                .iter()
                .map(|argument| self.sig(argument.clone()))
                .collect(),
        )
    }

    fn assembly(&mut self, name: &str) {
        let name = self.text(name);
        self.0.assemblies.push(Assembly {
            name,
            first_type: self.0.types.len() as TypeId,
            type_count: 0,
        });
    }

    /// Adds a type to the assembly added last. Structs have the given size.
    fn ty(&mut self, namespace: &str, name: &str, kind: TypeKind, size: u32) -> TypeId {
        let (namespace, name) = (self.text(namespace), self.text(name));
        let assembly = self.0.assemblies.len() as u32 - 1;
        let place = self.0.assemblies.last_mut().unwrap();
        place.type_count += 1;
        self.0.types.push(TypeDef {
            assembly,
            index: place.type_count - 1,
            namespace,
            name,
            declaring: None,
            parent: None,
            interfaces: vec![],
            flags: 1,
            kind,
            generics: vec![],
            size,
            fields: vec![],
            methods: vec![],
            properties: vec![],
            events: vec![],
        });
        self.0.types.len() as TypeId - 1
    }

    fn at(&mut self, id: TypeId) -> &mut TypeDef {
        &mut self.0.types[id as usize]
    }

    fn generics(&mut self, id: TypeId, names: &[&str]) {
        let names = names.iter().map(|name| self.text(name)).collect();
        self.at(id).generics = names;
    }

    fn field(&mut self, id: TypeId, name: &str, ty: TypeSig, flags: u16, offset: i32) {
        let field = FieldDef {
            name: self.text(name),
            ty: self.sig(ty),
            flags: flags | PUBLIC,
            offset,
            constant: None,
        };
        self.at(id).fields.push(field);
    }

    fn literal(&mut self, id: TypeId, name: &str, ty: TypeSig, value: Constant) {
        self.field(id, name, ty, LITERAL, -1);
        self.at(id).fields.last_mut().unwrap().constant = Some(value);
    }

    fn method(
        &mut self,
        id: TypeId,
        name: &str,
        ret: TypeSig,
        params: &[(&str, TypeSig)],
        flags: u16,
    ) -> u32 {
        let params: Vec<_> = params
            .iter()
            .map(|(name, ty)| (*name, ty.clone(), 0))
            .collect();
        self.method_with(id, name, ret, &params, flags)
    }

    /// Parameters have a name, a type and the flags `IN` and `OUT`.
    fn method_with(
        &mut self,
        id: TypeId,
        name: &str,
        ret: TypeSig,
        params: &[(&str, TypeSig, u16)],
        flags: u16,
    ) -> u32 {
        let params = params
            .iter()
            .map(|(name, ty, flags)| Param {
                name: self.text(name),
                ty: self.sig(ty.clone()),
                flags: *flags,
            })
            .collect();
        let method = MethodDef {
            name: self.text(name),
            params,
            ret: self.sig(ret),
            flags: flags | PUBLIC,
            impl_flags: 0,
            generics: vec![],
            rva: 0,
            sharers: 0,
        };
        self.at(id).methods.push(method);
        self.at(id).methods.len() as u32 - 1
    }

    fn property(&mut self, id: TypeId, name: &str, getter: Option<u32>, setter: Option<u32>) {
        let name = self.text(name);
        self.at(id).properties.push(PropertyDef {
            name,
            getter,
            setter,
        });
    }

    fn event(&mut self, id: TypeId, name: &str, delegate: TypeSig) {
        let [add, remove] = ["add_", "remove_"].map(|start| {
            self.method(
                id,
                &format!("{start}{name}"),
                TypeSig::Void,
                &[("value", delegate.clone())],
                0,
            )
        });
        let name = self.text(name);
        self.at(id).events.push(EventDef {
            name,
            add: Some(add),
            remove: Some(remove),
        });
    }

    fn delegate(
        &mut self,
        namespace: &str,
        name: &str,
        ret: TypeSig,
        params: &[(&str, TypeSig, u16)],
    ) -> TypeId {
        let id = self.ty(namespace, name, TypeKind::Delegate, 0);
        self.method(
            id,
            ".ctor",
            TypeSig::Void,
            &[("object", TypeSig::Object), ("method", TypeSig::IntPtr)],
            0,
        );
        self.method_with(id, "Invoke", ret, params, VIRTUAL);
        id
    }
}

pub fn api() -> GameApi {
    let build = Build {
        game_assembly: "0".repeat(64),
        metadata: "1".repeat(64),
        unity: "6000.3.19f1".into(),
    };
    let mut game = Game(GameApi {
        build,
        strings: vec![],
        signatures: vec![],
        assemblies: vec![],
        types: vec![],
    });
    let system = add_system(&mut game);
    add_fake_game(&mut game, &system);
    add_secrets(&mut game);
    add_shapes(&mut game, &system);
    assert!(game.0.is_consistent());
    game.0
}

struct System {
    nullable: TypeId,
    action: TypeId,
}

fn add_system(game: &mut Game) -> System {
    use TypeKind::{Class, Struct};
    game.assembly("mscorlib");
    let object = game.ty("System", "Object", Class, 0);
    game.method(object, ".ctor", TypeSig::Void, &[], 0);
    game.method(object, "ToString", TypeSig::String, &[], VIRTUAL);
    for name in ["String", "Type", "MethodInfo", "Exception"] {
        game.ty(
            if name == "MethodInfo" {
                "System.Reflection"
            } else {
                "System"
            },
            name,
            Class,
            0,
        );
    }
    for (name, size) in [
        ("Boolean", 1),
        ("Int32", 4),
        ("Single", 4),
        ("Double", 8),
        ("Int64", 8),
        ("IntPtr", 8),
        ("Void", 1),
    ] {
        game.ty("System", name, Struct, size);
    }
    let nullable = game.ty("System", "Nullable`1", Struct, 0);
    game.generics(nullable, &["T"]);
    for index in 0..7 {
        game.ty("System", &format!("Unused{index}"), Class, 0);
    }
    let action = game.delegate(
        "System",
        "Action`1",
        TypeSig::Void,
        &[("obj", TypeSig::TypeParam(0), 0)],
    );
    game.generics(action, &["T"]);
    let func = game.delegate(
        "System",
        "Func`2",
        TypeSig::TypeParam(1),
        &[("arg", TypeSig::TypeParam(0), 0)],
    );
    game.generics(func, &["T", "TResult"]);
    System { nullable, action }
}

fn add_fake_game(game: &mut Game, system: &System) {
    use TypeKind::{Class, Enum, Interface, Struct};
    use TypeSig::{Bool, F32, F64, I32, I64, String, Void};
    game.assembly("Assembly-CSharp");
    let vector = game.ty("Game", "Vector3", Struct, 12);
    let vector_sig = TypeSig::Named(vector);
    for (name, offset) in [("x", 0), ("y", 4), ("z", 8)] {
        game.field(vector, name, F32, 0, offset);
    }
    game.method(vector, "Scale", Void, &[("factor", F32)], 0);
    game.method(vector, "Length", F32, &[], VIRTUAL);

    let mode = game.ty("Game", "Mode", Enum, 1);
    let mode_sig = TypeSig::Named(mode);
    game.field(mode, "value__", TypeSig::U8, 0, 0);
    game.literal(mode, "Easy", mode_sig.clone(), Constant::UInt(0));
    game.literal(mode, "Hard", mode_sig.clone(), Constant::UInt(7));

    let hit = game.ty("Game", "HitInfo", Struct, 24);
    let hit_sig = TypeSig::Named(hit);
    game.field(hit, "name", String, 0, 0);
    game.field(hit, "points", I32, 0, 8);
    game.field(hit, "at", vector_sig.clone(), 0, 12);
    game.method(hit, "Double", I32, &[], 0);

    let big = game.ty("Game", "Big", Struct, 72);
    let big_sig = TypeSig::Named(big);
    game.field(big, "first", I64, 0, 0);
    game.field(big, "last", I64, 0, 64);

    let measure = game.ty("Game", "IMeasure", Interface, 0);
    game.method(measure, "Length", F32, &[], VIRTUAL);

    let player = game.ty("Game", "Player", Class, 0);
    let player_sig = TypeSig::Named(player);
    let int = game.sig(I32);
    game.field(player, "score", I32, 0, 0x10);
    game.field(player, "name", String, 0, 0x18);
    game.field(player, "friend", player_sig.clone(), 0, 0x20);
    game.field(player, "lastHit", hit_sig.clone(), 0, 0x28);
    game.field(player, "Count", I32, STATIC, 0);
    game.field(player, "Title", String, STATIC, 0);
    game.field(player, "hits", TypeSig::Array(int), 0, 0x40);

    let (number, text) = (game.by_ref(I32), game.by_ref(String));
    let hit_ref = game.by_ref(hit_sig.clone());
    let bonus = game.generic(system.nullable, &[I32]);
    let characters = game.sig(TypeSig::Char);
    let any = TypeSig::MethodParam(0);
    game.method(player, ".ctor", Void, &[("name", String)], 0);
    let six = [
        ("a", I32),
        ("b", F32),
        ("c", I64),
        ("d", F64),
        ("e", I32),
        ("f", F32),
    ];
    game.method(player, "Mix", F64, &six, 0);
    game.method(
        player,
        "Move",
        vector_sig.clone(),
        &[("by", vector_sig), ("scale", F32)],
        0,
    );
    game.method(player, "Describe", String, &[], VIRTUAL);
    game.method(player, "Parse", I32, &[("text", String)], STATIC);
    game.method(
        player,
        "Swap",
        Void,
        &[("number", number), ("text", text)],
        0,
    );
    game.method_with(
        player,
        "TryHit",
        Bool,
        &[("previous", hit_sig, 0), ("hit", hit_ref, OUT)],
        0,
    );
    game.method(player, "Echo", any.clone(), &[("value", any)], 0);
    let name = game.text("T");
    game.at(player).methods.last_mut().unwrap().generics = vec![name];
    game.method(player, "Score", I32, &[("value", I32)], 0);
    game.method(player, "Score", I32, &[("value", String)], 0);
    game.method(player, "Finish", Void, &[("score", I32)], 0);
    game.method(
        player,
        "Measure",
        I32,
        &[("text", TypeSig::Pointer(characters))],
        STATIC,
    );
    game.method(player, "Bonus", bonus.clone(), &[("value", bonus)], 0);
    game.method(player, "Grow", big_sig.clone(), &[("value", big_sig)], 0);
    game.method(player, "Rename", String, &[("newName", String)], 0);
    game.method(player, "Harder", mode_sig.clone(), &[("mode", mode_sig)], 0);
    game.method(player, "Never", I32, &[], STATIC);
    game.method(player, "Tick", I32, &[("value", I32)], STATIC);

    let boss = game.ty("Game", "Boss", Class, 0);
    let parent = game.sig(player_sig);
    game.at(boss).parent = Some(parent);
    game.method(boss, "Describe", String, &[], VIRTUAL);

    // A struct, because the fake game has no constructor for it and structs do not need one.
    let holder = game.ty("Game", "Holder`1", Struct, 0);
    game.generics(holder, &["T"]);
    game.method(
        holder,
        "Exchange",
        TypeSig::TypeParam(0),
        &[("value", TypeSig::TypeParam(0))],
        0,
    );
}

/// An assembly the bindings leave out.
fn add_secrets(game: &mut Game) {
    game.assembly("Sentry");
    game.ty("Sentry", "Hub", TypeKind::Class, 0);
    let token = game.ty("Sentry", "Token", TypeKind::Struct, 4);
    game.field(token, "value", TypeSig::I32, 0, 0);
}

fn add_shapes(game: &mut Game, system: &System) {
    use TypeKind::{Class, Struct};
    use TypeSig::{Bool, F32, I32, Object, String, Void};
    let hub = TypeSig::Named(game.0.assemblies[2].first_type);
    let token = TypeSig::Named(game.0.assemblies[2].first_type + 1);
    let vector = TypeSig::Named(game.0.assemblies[1].first_type);

    game.assembly("Shapes");
    let twin = game.ty("Shapes", "Twin", Class, 0);
    let machine = game.ty("", "<Start>d__1", Struct, 4);
    game.at(machine).declaring = Some(twin);
    game.field(machine, "<>1__state", I32, 0, 0);
    game.method(machine, "MoveNext", Void, &[], VIRTUAL);

    let mixed = game.ty("Shapes", "Mixed", Struct, 24);
    game.field(mixed, "<Ready>k__BackingField", Bool, 0, 0);
    game.field(mixed, "letter", TypeSig::Char, 0, 2);
    game.field(mixed, "at", vector.clone(), 0, 4);
    let int = game.sig(I32);
    game.field(mixed, "raw", TypeSig::Pointer(int), 0, 16);
    let ready = game.method(mixed, "get_Ready", Bool, &[], 0);
    game.property(mixed, "Ready", Some(ready), None);
    game.method(mixed, "ToString", String, &[], VIRTUAL);
    game.literal(mixed, "Limit", TypeSig::I16, Constant::Int(-3));
    game.literal(mixed, "Ratio", F32, Constant::Float(0.5));
    let text = game.text("mixed");
    game.literal(mixed, "Name", String, Constant::Text(text));

    let service = game.ty("Shapes", "Service", Class, 0);
    game.at(service).flags |= ABSTRACT;
    game.field(service, "<Level>k__BackingField", I32, 0, 0x10);
    game.field(service, "<Lost>k__BackingField", I32, 0, 0x14);
    game.field(service, "Changed", Object, 0, 0x18);
    game.field(service, "hub", hub.clone(), 0, 0x20);
    game.field(service, "secret", token.clone(), 0, 0x28);
    game.method(service, ".ctor", Void, &[("any", Object)], 0);
    game.method(service, ".ctor", Void, &[("hub", hub)], 0);
    let getter = game.method(service, "get_Level", I32, &[], 0);
    let setter = game.method(service, "set_Level", Void, &[("value", I32)], 0);
    game.property(service, "Level", Some(getter), Some(setter));
    let item = game.method(service, "get_Item", String, &[("index", I32)], 0);
    game.property(service, "Item", Some(item), None);
    game.method(service, "System.IDisposable.Dispose", Void, &[], VIRTUAL);
    game.method(service, "Use", Void, &[("secret", token)], 0);
    let (number, text) = (game.by_ref(I32), game.by_ref(String));
    game.method(service, "Slot", number, &[("index", I32)], 0);
    game.method(service, "TextSlot", text, &[], 0);
    game.method(
        service,
        "Vary",
        Void,
        &[("list", TypeSig::TypedReference)],
        0,
    );
    let place = game.by_ref(vector.clone());
    game.method_with(
        service,
        "Look",
        Void,
        &[("at", place.clone(), IN), ("", Object, 0)],
        0,
    );
    let moved = game.delegate(
        "Shapes",
        "Moved",
        Void,
        &[("to", place, IN), ("fast", Bool, 0)],
    );
    let changed = game.generic(system.action, &[I32]);
    game.event(service, "Changed", changed);
    game.event(service, "Moved", TypeSig::Named(moved));

    game.assembly("Shapes.Copy");
    game.ty("Shapes", "Twin", Class, 0);
}
