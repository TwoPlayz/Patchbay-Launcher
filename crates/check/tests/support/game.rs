//! A made-up game in two builds. The fixtures are compiled against the old one and checked against
//! the new one, as after an update.

use patchbay_gameapi::{
    Assembly, Build, Constant, FieldDef, GameApi, MethodDef, Param, PropertyDef, SigId, TypeDef,
    TypeId, TypeKind, TypeSig,
};

const PUBLIC: u16 = 6;
const STATIC: u16 = 0x10;
const ABSTRACT: u16 = 0x440;
const LITERAL: u16 = 0x8050;

#[derive(Clone, Copy, PartialEq)]
pub enum Age {
    Old,
    New,
}

struct Game {
    api: GameApi,
    /// Code positions given out so far.
    code: u32,
}

impl Game {
    fn text(&mut self, text: &str) -> u32 {
        let strings = &mut self.api.strings;
        strings
            .iter()
            .position(|known| known == text)
            .unwrap_or_else(|| {
                strings.push(text.to_owned());
                strings.len() - 1
            }) as u32
    }

    fn sig(&mut self, sig: TypeSig) -> SigId {
        let signatures = &mut self.api.signatures;
        signatures
            .iter()
            .position(|known| *known == sig)
            .unwrap_or_else(|| {
                signatures.push(sig);
                signatures.len() - 1
            }) as SigId
    }

    fn assembly(&mut self, name: &str) {
        let name = self.text(name);
        let first_type = self.api.types.len() as TypeId;
        self.api.assemblies.push(Assembly {
            name,
            first_type,
            type_count: 0,
        });
    }

    /// `Namespace.Name` in the assembly added last.
    fn ty(&mut self, full_name: &str, kind: TypeKind) -> TypeId {
        let (namespace, name) = full_name.rsplit_once('.').unwrap();
        let (namespace, name) = (self.text(namespace), self.text(name));
        let assembly = self.api.assemblies.len() as u32 - 1;
        let place = self.api.assemblies.last_mut().unwrap();
        place.type_count += 1;
        self.api.types.push(TypeDef {
            assembly,
            index: place.type_count - 1,
            namespace,
            name,
            declaring: None,
            parent: None,
            interfaces: vec![],
            flags: if kind == TypeKind::Interface { 0xa1 } else { 1 },
            kind,
            generics: vec![],
            size: 0,
            fields: vec![],
            methods: vec![],
            properties: vec![],
            events: vec![],
        });
        self.api.types.len() as TypeId - 1
    }

    fn at(&mut self, id: TypeId) -> &mut TypeDef {
        &mut self.api.types[id as usize]
    }

    fn field(
        &mut self,
        id: TypeId,
        name: &str,
        ty: TypeSig,
        flags: u16,
        offset: i32,
        constant: Option<Constant>,
    ) {
        let (name, ty) = (self.text(name), self.sig(ty));
        self.at(id).fields.push(FieldDef {
            name,
            ty,
            flags: flags | PUBLIC,
            offset,
            constant,
        });
    }

    fn enumeration(&mut self, full_name: &str, members: &[&str]) {
        let id = self.ty(full_name, TypeKind::Enum);
        self.at(id).size = 4;
        self.field(id, "value__", TypeSig::I32, 0, 0, None);
        for (value, name) in members.iter().enumerate() {
            self.field(
                id,
                name,
                TypeSig::Named(id),
                LITERAL,
                -1,
                Some(Constant::Int(value as i64)),
            );
        }
    }

    fn method(
        &mut self,
        id: TypeId,
        name: &str,
        ret: TypeSig,
        params: &[(&str, TypeSig)],
    ) -> &mut MethodDef {
        self.code += 0x100;
        let params = params
            .iter()
            .map(|(name, ty)| Param {
                name: self.text(name),
                ty: self.sig(ty.clone()),
                flags: 0,
            })
            .collect();
        let method = MethodDef {
            name: self.text(name),
            params,
            ret: self.sig(ret),
            flags: PUBLIC,
            impl_flags: 0,
            generics: vec![],
            rva: self.code,
            sharers: 1,
        };
        let methods = &mut self.at(id).methods;
        methods.push(method);
        methods.last_mut().unwrap()
    }

    fn property(&mut self, id: TypeId, name: &str, ty: TypeSig) {
        self.method(id, &format!("get_{name}"), ty.clone(), &[]);
        self.method(id, &format!("set_{name}"), TypeSig::Void, &[("value", ty)]);
        let count = self.at(id).methods.len() as u32;
        let name = self.text(name);
        self.at(id).properties.push(PropertyDef {
            name,
            getter: Some(count - 2),
            setter: Some(count - 1),
        });
    }
}

pub fn api(age: Age) -> GameApi {
    let is_new = age == Age::New;
    let build = Build {
        game_assembly: if is_new { "b" } else { "a" }.repeat(64),
        metadata: "1".repeat(64),
        unity: "6000.3.19f1".into(),
    };
    let api = GameApi {
        build,
        strings: vec![],
        signatures: vec![],
        assemblies: vec![],
        types: vec![],
    };
    let mut game = Game { api, code: 0x1000 };
    add_engine_libraries(&mut game);
    add_menu(&mut game);
    add_online(&mut game);
    add_band(&mut game, is_new);
    assert!(game.api.is_consistent());
    game.api
}

fn add_engine_libraries(game: &mut Game) {
    use TypeKind::Class;
    use TypeSig::{F32, MethodParam, String, TypeParam, Void};
    game.assembly("mscorlib");
    game.ty("System.Object", Class);
    let file = game.ty("System.IO.File", Class);
    game.method(file, "ReadAllText", String, &[("path", String)])
        .flags |= STATIC;
    let ty = game.ty("System.Type", Class);
    game.method(ty, "GetType", TypeSig::Named(ty), &[("typeName", String)])
        .flags |= STATIC;
    let parameter = game.text("T");
    let list = game.ty("System.Collections.Generic.List`1", Class);
    game.at(list).generics = vec![parameter];
    game.method(list, ".ctor", Void, &[]);
    game.method(list, "Add", Void, &[("item", TypeParam(0))]);

    game.assembly("UnityEngine.CoreModule");
    let application = game.ty("UnityEngine.Application", Class);
    game.method(application, "OpenURL", Void, &[("url", String)])
        .flags |= STATIC;
    game.method(application, "Quit", Void, &[]).flags |= STATIC;
    game.method(application, "get_dataPath", String, &[]).flags |= STATIC;
    let time = game.ty("UnityEngine.Time", Class);
    game.method(time, "set_timeScale", Void, &[("value", F32)])
        .flags |= STATIC;
    let memory = game.ty("UnityEngine.NativeMemory", Class);
    game.method(
        memory,
        "Copy",
        Void,
        &[("from", TypeSig::IntPtr), ("size", TypeSig::I32)],
    )
    .flags |= STATIC;
    let behaviour = game.ty("UnityEngine.MonoBehaviour", Class);
    game.method(behaviour, ".ctor", Void, &[]);
    game.method(behaviour, "StartCoroutine", Void, &[("methodName", String)]);
    let object = game.ty("UnityEngine.GameObject", Class);
    game.method(object, "SendMessage", Void, &[("methodName", String)]);
    let add = game.method(object, "AddComponent", MethodParam(0), &[]);
    (add.rva, add.sharers, add.generics) = (0, 0, vec![parameter]);
    add_ways_out(game);
}

/// What the engine and its libraries could do for a mod.
fn add_ways_out(game: &mut Game) {
    use TypeKind::{Class, Struct};
    use TypeSig::{I32, IntPtr, Object, String, U8, U32, Void};
    let bytes = TypeSig::Array(game.sig(U8));
    let object = game.ty("UnityEngine.Object", Class);
    game.field(object, "m_CachedPtr", IntPtr, 0, 0x10, None);
    let handle = game.ty("UnityEngine.Playables.PlayableHandle", Struct);
    game.at(handle).size = 16;
    game.field(handle, "m_Handle", IntPtr, 0, 0, None);
    game.field(handle, "m_Version", U32, 0, 8, None);
    let clipboard = game.ty("UnityEngine.GUIUtility", Class);
    game.method(clipboard, "get_systemCopyBuffer", String, &[])
        .flags |= STATIC;
    game.method(
        clipboard,
        "set_systemCopyBuffer",
        Void,
        &[("value", String)],
    )
    .flags |= STATIC;
    let json = game.ty("UnityEngine.JsonUtility", Class);
    let parameters = [("json", String), ("objectToOverwrite", Object)];
    game.method(json, "FromJsonOverwrite", Void, &parameters)
        .flags |= STATIC;
    game.method(json, "ToJson", String, &[("obj", Object)])
        .flags |= STATIC;
    let preferences = game.ty("UnityEngine.PlayerPrefs", Class);
    game.method(
        preferences,
        "SetInt",
        Void,
        &[("key", String), ("value", I32)],
    )
    .flags |= STATIC;
    let bundle = game.ty("UnityEngine.AssetBundle", Class);
    game.method(
        bundle,
        "LoadFromMemory",
        TypeSig::Named(bundle),
        &[("binary", bytes)],
    )
    .flags |= STATIC;
    let event = game.ty("UnityEngine.AnimationEvent", Class);
    game.method(event, ".ctor", Void, &[]);
    game.property(event, "functionName", String);
    let video = game.ty("UnityEngine.Video.VideoPlayer", Class);
    game.property(video, "url", String);

    game.assembly("Unity.Addressables");
    let addressables = game.ty("UnityEngine.AddressableAssets.Addressables", Class);
    game.method(addressables, "Load", Void, &[("key", String)])
        .flags |= STATIC;
    game.assembly("Unity.Collections");
    let text = game.ty("Unity.Collections.NativeText", Struct);
    game.at(text).size = 16;
    game.field(text, "m_Buffer", IntPtr, 0, 0, None);
    game.field(text, "m_Length", I32, 0, 8, None);
    game.assembly("SomeLibrary");
    let library = game.ty("SomeLibrary.Printer", Class);
    game.method(library, "Print", Void, &[]).flags |= STATIC;
}

/// Nothing here matters to other players. It is the same in both builds.
fn add_menu(game: &mut Game) {
    use TypeKind::{Class, Interface, Struct};
    use TypeSig::{Bool, F32, I32, MethodParam, String, TypeParam, Void};
    game.assembly("Assembly-CSharp");
    let page = game.ty("RebirthClient.Menu.Page", Class);
    let special = game.ty("RebirthClient.Menu.SpecialPage", Class);
    let parent = game.sig(TypeSig::Named(page));
    game.at(special).parent = Some(parent);
    game.method(page, ".ctor", Void, &[]);
    game.method(page, "Show", Void, &[]);
    game.method(page, "Draw", Void, &[]).flags |= ABSTRACT;
    game.at(page).methods.last_mut().unwrap().rva = 0;
    game.method(special, "Sparkle", Void, &[]);

    let size = game.ty("RebirthClient.Menu.Size", Struct);
    game.at(size).size = 8;
    game.field(size, "width", F32, 0, 0, None);
    game.field(size, "height", F32, 0, 4, None);
    game.method(size, ".ctor", Void, &[("width", F32), ("height", F32)]);
    game.property(size, "Longest", F32);

    // It contains a reference, so it is a class in C#.
    let state = game.ty("RebirthClient.Menu.PageState", Struct);
    game.at(state).size = 16;
    game.field(state, "title", String, 0, 0, None);
    game.field(state, "entries", I32, 0, 8, None);

    let menu = game.ty("RebirthClient.Menu.MenuManager", Class);
    let rows = game.sig(I32);
    game.field(menu, "depth", I32, 0, 0x10, None);
    game.method(menu, ".ctor", Void, &[]);
    game.method(menu, "Update", Void, &[]);
    game.method(menu, "Open", Bool, &[("page", String)]);
    game.method(menu, "Select", Void, &[("index", I32)]);
    game.method(menu, "Select", Void, &[("name", String)]);
    game.method(
        menu,
        "Layout",
        Void,
        &[("width", F32), ("rows", TypeSig::ByRef(rows))],
    );
    game.method(
        menu,
        "Current",
        TypeSig::Named(special),
        &[("fallback", TypeSig::Named(special))],
    );
    game.method(
        menu,
        "Resize",
        Void,
        &[("from", TypeSig::Named(size)), ("to", TypeSig::Named(size))],
    );
    game.method(menu, "Restore", Void, &[("state", TypeSig::Named(state))]);
    game.method(menu, "Remember", TypeSig::Named(state), &[]);
    game.method(menu, "Count", I32, &[]).flags |= STATIC;
    game.method(menu, "IsOpen", Bool, &[]).sharers = 4;
    let stripped = game.method(menu, "Stripped", Void, &[]);
    (stripped.rva, stripped.sharers) = (0, 0);
    let name = game.text("T");
    let generic = game.method(menu, "Map", Void, &[("value", MethodParam(0))]);
    (generic.rva, generic.sharers, generic.generics) = (0, 0, vec![name]);
    game.property(menu, "Title", String);

    let input = game.ty("RebirthClient.Menu.IInput", Interface);
    let poll = game.method(input, "Poll", Void, &[]);
    (poll.rva, poll.sharers) = (0, 0);
    poll.flags |= ABSTRACT;
    let holder = game.ty("RebirthClient.Menu.Holder`1", Class);
    game.at(holder).generics = vec![name];
    game.method(holder, "Put", Void, &[("value", TypeParam(0))]);
}

fn add_online(game: &mut Game) {
    use TypeKind::Class;
    use TypeSig::{Bool, String, Void};
    game.assembly("RebirthApiClient");
    let manager = game.ty("RebirthApiClient.Unity.RebirthApiManager", Class);
    game.method(manager, "StartStream", Void, &[]);
    game.method(manager, "get_IsLoggedIn", Bool, &[]);
    game.assembly("RebirthClient.Common");
    let achievement = game.ty(
        "RebirthClient.Common.Achievements.CheckboxAchievement",
        Class,
    );
    game.method(achievement, "MarkCompletion", Void, &[]);
    let cosmetic = game.ty("RebirthClient.Common.Cosmetics.Cosmetic", Class);
    game.method(cosmetic, "IsAvailable", Bool, &[]);
    let files = game.ty("RebirthClient.Common.Helpers.FileHelper", Class);
    game.method(
        files,
        "Write",
        Void,
        &[("name", String), ("content", String)],
    )
    .flags |= STATIC;
    let playlists = game.ty("RebirthClient.Common.Playlists.PlaylistContainer", Class);
    game.method(playlists, "SetFolderPath", Void, &[("folder", String)]);
    game.method(playlists, "Rename", Void, &[("title", String)]);
    let paths = TypeSig::Array(game.sig(String));
    game.field(playlists, "_file", String, 0, 0x10, None);
    game.field(playlists, "_savePaths", paths, 0, 0x18, None);
    let login = game.ty("RebirthClient.Menu.SendCodeWindow", Class);
    game.method(login, "ValidateEmail", Bool, &[("email", String)]);
    let status = game.ty("RebirthApiClient.Core.Room.RoomStatus", Class);
    game.enumeration(
        "RebirthApiClient.Core.Room.EGameRoomState",
        &["Waiting", "Playing"],
    );
    let guid = game.ty("System.Guid", TypeKind::Struct);
    game.at(guid).size = 16;
    let id = TypeSig::Named(guid);
    let user = game.ty("RebirthClient.Common.Players.Network.SocialUser", Class);
    game.method(user, "get_Id", id.clone(), &[]);
    game.method(user, "get_IdSteam", String, &[]);
    game.method(user, "get_DisplayName", String, &[]);
    let social = game.ty("RebirthClient.Common.Players.Network.SocialManager", Class);
    game.method(social, "get_IsHost", Bool, &[]);
    game.method(social, "Join", Void, &[("account", id.clone())]);
    game.method(social, "Greet", Void, &[("joinKey", String)]);
    game.method(social, "GetStatus", TypeSig::Named(status), &[]);
    let ids = TypeSig::Array(game.sig(id));
    game.field(social, "_known", ids, 0, 0x10, None);
    let account = game.ty("RebirthClient.Common.ApiClient.Account", Class);
    game.method(
        account,
        "Bind",
        Void,
        &[("provider", String), ("authToken", String)],
    );
}

/// Part of what everybody plays, and what the update changes.
fn add_band(game: &mut Game, is_new: bool) {
    use TypeKind::{Class, Struct};
    use TypeSig::{Bool, F32, I32, String, Void};
    game.assembly("RebirthCommon");
    let place = game.ty(
        "RebirthCommon.Engine.Place",
        if is_new { Class } else { Struct },
    );
    if !is_new {
        game.at(place).size = 4;
    }
    game.field(place, "lane", I32, 0, 0, None);
    let point = game.ty("RebirthCommon.Engine.Point", Struct);
    game.at(point).size = 8;
    game.field(point, "x", if is_new { F32 } else { I32 }, 0, 0, None);
    game.field(point, "y", I32, 0, 4, None);

    let band = game.ty("RebirthCommon.Engine.Band", Class);
    game.field(band, "combo", if is_new { F32 } else { I32 }, 0, 0x10, None);
    game.method(band, ".ctor", Void, &[]);
    game.method(band, "Reset", Void, &[]);
    game.method(band, "GetScore", I32, &[]);
    game.method(band, "AddScore", Void, &[("points", I32)]);
    game.method(band, "AddScore", Void, &[("points", I32), ("big", Bool)]);
    game.method(
        band,
        if is_new { "IsPerfected" } else { "IsPerfect" },
        Bool,
        &[],
    );
    game.method(
        band,
        "Find",
        I32,
        &[("song", if is_new { String } else { I32 })],
    );
    let average = game.method(band, "Average", F32, &[]);
    average.flags |= if is_new { STATIC } else { 0 };
    game.method(band, "Where", TypeSig::Named(place), &[]);
    // A class in C#, as PageState.
    let solo = game.ty("RebirthCommon.Engine.Solo", Struct);
    game.at(solo).size = 16;
    game.field(solo, "player", String, 0, 0, None);
    game.field(solo, "notes", I32, 0, 8, None);
    game.method(band, "Play", Void, &[("solo", TypeSig::Named(solo))]);

    // It moved to another namespace.
    game.ty(
        if is_new {
            "RebirthCommon.Scoring.StarCounter"
        } else {
            "RebirthCommon.Engine.StarCounter"
        },
        Class,
    );

    if is_new {
        game.enumeration(
            "RebirthCommon.Engine.Difficulty",
            &["Easy", "Hard", "Harder", "Expert"],
        );
    } else {
        game.enumeration(
            "RebirthCommon.Engine.Difficulty",
            &["Easy", "Hard", "Expert", "Gone"],
        );
    }
    let limits = game.ty("RebirthCommon.Engine.Limits", Class);
    let players = if is_new { 5 } else { 4 };
    game.field(
        limits,
        "Players",
        I32,
        LITERAL,
        -1,
        Some(Constant::Int(players)),
    );
    game.field(
        limits,
        "Ratio",
        F32,
        LITERAL,
        -1,
        Some(Constant::Float(0.5)),
    );
}
