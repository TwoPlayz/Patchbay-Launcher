//! The rules and the checker against the index of the real game.
//!
//! These tests need `.dev/index.pbapi`, which is made from the game's files and therefore not part of
//! the repository. Without it they only say so.

mod support {
    pub mod game;
    pub mod sdk;
}

use patchbay_check::closed::{self, Part};
use patchbay_check::policy::{self, GameName, Touch};
use patchbay_check::{Context, Game, Mod, check_mod};
use patchbay_clr::{MethodSig, Type};
use patchbay_core::diagnostic::Severity;
use patchbay_core::sandbox::WayOut::{self, *};
use patchbay_gameapi::GameApi;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::Instant;
use support::sdk::{WORLD, load, manifest, repository};

fn index() -> Option<GameApi> {
    let path = repository().join(".dev/index.pbapi");
    if !path.is_file() {
        println!("skipped: there is no {}", path.display());
        return None;
    }
    Some(GameApi::read(&path).unwrap())
}

/// Names of all types with their members. Fields count as the accessors the bindings give them.
fn names(api: &GameApi) -> HashMap<String, HashSet<String>> {
    let mut names: HashMap<String, HashSet<String>> = HashMap::new();
    for (id, ty) in api.types.iter().enumerate() {
        let members = names
            .entry(api.full_name(id as u32).to_string())
            .or_default();
        members.extend(
            ty.methods
                .iter()
                .map(|method| api.text(method.name).to_owned()),
        );
        for field in &ty.fields {
            let name = api.text(field.name);
            members.extend([format!("get_{name}"), format!("set_{name}")]);
        }
    }
    names
}

fn is_below(ty: &str, namespace: &str) -> bool {
    ty.strip_prefix(namespace)
        .is_some_and(|rest| rest.starts_with('.'))
}

/// A rule for something that does not exist protects nobody.
#[test]
fn every_rule_names_something_in_the_game() {
    let Some(api) = index() else { return };
    let names = names(&api);
    let mut missing = Vec::new();
    let open = closed::OPEN_NAMESPACES
        .iter()
        .map(|namespace| namespace.trim_end_matches(".*"));
    let namespaces = open
        .filter(|namespace| !namespace.is_empty())
        .chain(
            closed::CLOSED_NAMESPACES
                .iter()
                .map(|(namespace, _)| *namespace),
        )
        .chain(policy::SERVICE_NAMESPACES.iter().copied())
        .chain(policy::ONLINE_NAMESPACES.iter().copied())
        .chain(policy::PLAY_NAMESPACES.iter().copied());
    for namespace in namespaces {
        if !names.keys().any(|ty| is_below(ty, namespace)) {
            missing.push(namespace.to_owned());
        }
    }
    let members = policy::OUT_OF_REACH
        .iter()
        .chain(policy::ONLY_TO_READ)
        .map(|(ty, member, _)| (*ty, *member));
    let members = members
        .chain(policy::ACCOUNT_TYPES.iter().map(|ty| (*ty, "*")))
        .chain(policy::PLAY_MEMBERS.iter().copied())
        .chain(
            closed::CLOSED_MEMBERS
                .iter()
                .map(|(ty, member, _)| (*ty, *member)),
        )
        // Some of these are namespaces.
        .chain(
            closed::HARMLESS_PATHS
                .iter()
                .copied()
                .filter(|(ty, _)| !names.keys().any(|name| is_below(name, ty))),
        );
    for (ty, member) in members {
        let has = |members: &HashSet<String>| member == "*" || members.contains(member);
        let exists = match ty {
            "*" => names
                .iter()
                .any(|(ty, members)| is_below(ty, "RebirthClient") && has(members)),
            _ => names.get(ty).is_some_and(has),
        };
        if !exists {
            missing.push(format!("{ty}.{member}"));
        }
    }
    assert!(missing.is_empty(), "not in the game: {missing:#?}");
}

/// Everything known that leads out of the real game, and close to it what mods need.
#[test]
fn the_ways_out_of_the_game_are_closed() {
    let Some(api) = index() else { return };
    let nothing = MethodSig::new(false, Type::Void, vec![]);
    // All overloads of a method, or both accessors of a field.
    let ways = |ty: &str, member: &str| -> Vec<Option<WayOut>> {
        let id = (0..api.types.len() as u32).find(|id| api.full_name(*id) == *ty);
        let id = id.unwrap_or_else(|| panic!("there is no {ty}"));
        let methods = api
            .ty(id)
            .methods
            .iter()
            .filter(|method| api.text(method.name) == member)
            .map(Part::Method);
        let fields = api
            .ty(id)
            .fields
            .iter()
            .filter(|field| api.text(field.name) == member)
            .map(Part::Set);
        let found: Vec<_> = methods
            .chain(fields)
            .map(|part| closed::member_way_out(&api, id, part, &nothing))
            .collect();
        assert!(!found.is_empty(), "there is no {ty}.{member}");
        found
    };
    for (ty, member, way) in WAYS_OUT {
        assert!(
            ways(ty, member).contains(&Some(*way)),
            "{ty}.{member}: {:?}",
            ways(ty, member)
        );
    }
    for (ty, member) in INSIDE {
        assert!(
            ways(ty, member).contains(&None),
            "{ty}.{member}: {:?}",
            ways(ty, member)
        );
    }
}

const WAYS_OUT: &[(&str, &str, WayOut)] = &[
    (
        "RebirthClient.Common.Campaign.CampaignState",
        "_campaignSavePaths",
        Files,
    ),
    ("RebirthClient.Common.Helpers.FileHelper", ".cctor", Files),
    (
        "RebirthClient.Common.Helpers.SongEntryExtensions",
        "WriteSongReport",
        Files,
    ),
    (
        "RebirthClient.Common.Playlists.PlaylistContainer",
        "SetFolderPath",
        Files,
    ),
    (
        "RebirthClient.Common.Playlists.PlaylistContainer",
        "_file",
        Files,
    ),
    (
        "RebirthClient.Common.Settings.SettingsManager",
        "_settingsPath",
        Files,
    ),
    (
        "RebirthCommon.IO.ByteText.ByteEncodedText",
        "LoadFile",
        Files,
    ),
    ("System.IO.File", "ReadAllText", Files),
    ("TMPro.TMP_FontAsset", "CreateFontAsset", Files),
    ("UnityEngine.AssetBundle", "LoadAsset", Files),
    ("UnityEngine.PlayerPrefs", "SetString", Files),
    ("RebirthApiClient.Core.ApiClient", "SetServerUrl", Network),
    ("UnityEngine.Video.VideoPlayer", "set_url", Network),
    ("RebirthCommon.Parsing.TimedCollection`1", ".ctor", Native),
    ("System.Runtime.CompilerServices.Unsafe", "As", Native),
    ("Unity.Collections.NativeArray`1", ".ctor", Native),
    ("UnityEngine.Object", "m_CachedPtr", Native),
    ("UnityEngine.Texture2D", "CreateExternalTexture", Native),
    ("System.Activator", "CreateInstance", Dynamic),
    ("System.Reflection.MethodBase", "Invoke", Dynamic),
    ("UnityEngine.AnimationEvent", "m_FunctionName", Dynamic),
    ("UnityEngine.GameObject", "GetComponent", Dynamic),
    ("UnityEngine.GameObject", "SendMessage", Dynamic),
    ("UnityEngine.JsonUtility", "FromJson", Dynamic),
    ("UnityEngine.JsonUtility", "ToJson", Dynamic),
    ("System.Text.Json.JsonSerializer", "Serialize", Dynamic),
    ("UnityEngine.MonoBehaviour", "Invoke", Dynamic),
    ("UnityEngine.MonoBehaviour", "StartCoroutine", Dynamic),
    ("System.Diagnostics.Process", "Start", Process),
    ("TMPro.TMP_InputField", "ProcessEvent", Process),
    ("UnityEngine.Application", "OpenURL", Process),
    ("UnityEngine.GUIUtility", "get_systemCopyBuffer", Process),
    ("UnityEngine.SystemInfo", "get_deviceName", Process),
    (
        "RebirthClient.Gameplay.Controllers.VocalsController",
        "GetMicrophoneData",
        Process,
    ),
    ("RebirthClient.MicrophoneHelper", "GetData", Process),
    (
        "UnityEngine.InputSystem.InputSettings",
        "set_backgroundBehavior",
        Process,
    ),
    ("UnityEngine.Application", "get_persistentDataPath", Files),
    ("UnityEngine.Application", "get_dataPath", Files),
];

const INSIDE: &[(&str, &str)] = &[
    ("Cysharp.Threading.Tasks.UniTask", "Delay"),
    ("RebirthClient.Common.Song.SongManager", "GetSongNode"),
    ("RebirthClient.Gameplay.GameplayManager", "FinishSong"),
    ("RebirthCommon.Engine.Band", ".ctor"),
    ("System.Collections.Generic.List`1", "Add"),
    ("TMPro.TMP_Text", "set_text"),
    ("UnityEngine.Component", "GetComponent"),
    ("UnityEngine.Events.UnityEvent", "AddListener"),
    ("UnityEngine.GameObject", "AddComponent"),
    ("UnityEngine.GameObject", "GetComponent"),
    ("UnityEngine.ImageConversion", "EncodeToPNG"),
    ("UnityEngine.InputSystem.InputSystem", "get_devices"),
    ("UnityEngine.Material", "SetColor"),
    ("UnityEngine.MonoBehaviour", "StartCoroutine"),
    ("UnityEngine.Object", "Instantiate"),
    ("UnityEngine.Resources", "Load"),
    ("UnityEngine.SceneManagement.SceneManager", "GetActiveScene"),
    ("UnityEngine.Sprite", "Create"),
    ("UnityEngine.Texture2D", ".ctor"),
    ("UnityEngine.Transform", "Find"),
];

/// What tells who the player is, lets others log in as them or join a party. Mods can use the internet, so
/// they must not even see it.
#[test]
fn the_players_account_is_closed() {
    let Some(api) = index() else { return };
    let watch = Touch::Patch { can_change: false };
    let names = names(&api);
    let reach = |ty: &str, member: &str| {
        assert!(
            names
                .get(ty)
                .is_some_and(|members| members.contains(member)),
            "there is no {ty}.{member}"
        );
        [
            Touch::Call {
                returns_nothing: false,
            },
            watch,
        ]
        .map(|touch| GameName::new(ty, member).out_of_reach(touch))
    };
    assert!(names.contains_key(policy::SERVICE_EVENTS));
    for (ty, member) in ACCOUNT {
        assert!(
            reach(ty, member).iter().all(Option::is_some),
            "{ty}.{member}"
        );
    }
    for (ty, member) in PARTY {
        assert_eq!(reach(ty, member), [None, None], "{ty}.{member}");
    }
}

const ACCOUNT: &[(&str, &str)] = &[
    ("RebirthApiClient.Core.ApiClient", "SetServerUrl"),
    ("RebirthApiClient.Core.Room.RoomStatus", "get_JoinKey"),
    (
        "RebirthApiClient.Unity.RebirthApiManager",
        "LoginWithLocalAuthToken",
    ),
    ("RebirthApiClient.Unity.RebirthApiManager", "get_FriendCode"),
    ("RebirthApiClient.Unity.RebirthApiManager", "get_UserId"),
    (
        "RebirthApiClient.Unity.Room.RoomHandle",
        "get_<RoomKey>k__BackingField",
    ),
    ("RebirthClient.Common.ApiClient.OAuth.SteamLogin", "Login"),
    ("RebirthClient.Common.GlobalVariables", "get_GameServer"),
    (
        "RebirthClient.Common.Players.Network.SocialManager",
        "get_RoomId",
    ),
    ("RebirthClient.Common.Players.Network.SocialUser", "get_Id"),
    (
        "RebirthClient.Common.Players.Network.SocialUser",
        "get_IdSteam",
    ),
    (
        "RebirthClient.Common.Players.Network.SocialUser",
        "get_PlatformOnlineId",
    ),
    (
        "RebirthClient.Common.Players.Reactions.ReactionReceivedEventArgs",
        "get_SenderAccountId",
    ),
    (
        "RebirthClient.Menu.FriendsMenu.FriendManagerMenu",
        "get_FriendCode",
    ),
];

const PARTY: &[(&str, &str)] = &[
    ("RebirthClient.Common.GlobalVariables", "get_Social"),
    ("RebirthClient.Common.Players.NetworkPlayer", "get_User"),
    (
        "RebirthClient.Common.Players.Network.SocialManager",
        "get_RoomHost",
    ),
    (
        "RebirthClient.Common.Players.Network.SocialUser",
        "get_DisplayName",
    ),
    ("RebirthClient.Common.Players.Profile", "get_Name"),
];

#[test]
fn an_ordinary_mod_fits_the_real_game() {
    let Some(api) = index() else { return };
    let started = Instant::now();
    let game = Game::new(api).unwrap();
    println!("bindings: {:.2?}", started.elapsed());

    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("real");
    fs::create_dir_all(&folder).unwrap();
    let bindings = folder.join("StageTour.dll");
    fs::write(
        &bindings,
        patchbay_bindgen::generate(game.api()).unwrap().dll,
    )
    .unwrap();
    // As `<ImplicitUsings>` does.
    let usings = folder.join("Usings.cs");
    let namespaces = [
        "System",
        "System.Collections.Generic",
        "System.IO",
        "System.Linq",
        "System.Threading",
    ];
    fs::write(
        &usings,
        namespaces
            .map(|name| format!("global using {name};\n"))
            .concat(),
    )
    .unwrap();
    let mut compiler = WORLD.compiler();
    compiler.references[0] = bindings;
    let source = repository().join("crates/bindgen/tests/dotnet/Mod");
    let dll = compiler.compile("Example", "real", &[source.join("ExampleMod.cs"), usings]);

    let manifest = manifest("tester.example", &["Example.dll"], "side = \"client\"", "");
    let subject = Mod::new(manifest, vec![load(&dll)]).with_sources(source);
    let started = Instant::now();
    let checked = check_mod(&subject, &Context::new(&game, &WORLD.platform));
    println!("check: {:.2?}", started.elapsed());
    let problems: Vec<_> = checked
        .diagnostics
        .iter()
        .filter(|problem| problem.severity != Severity::Note)
        .map(|problem| {
            (
                problem.code.id,
                &problem.message,
                &problem.notes,
                problem.labels.first().map(|label| label.span),
            )
        })
        .collect();
    assert!(problems.is_empty(), "{problems:#?}");

    // The way back from the bindings leads to the names of the game.
    let api = game.api();
    let patched: Vec<String> = checked
        .patches
        .iter()
        .map(|patch| {
            let method = &api.ty(patch.target.ty).methods[patch.target.index as usize];
            format!(
                "{}.{}",
                api.full_name(patch.target.ty),
                api.text(method.name)
            )
        })
        .collect();
    assert_eq!(
        patched,
        [
            "RebirthClient.Gameplay.GameplayManager.FinishSong",
            "RebirthClient.Gameplay.GameplayManager.get_BandScore",
            "RebirthClient.Common.Song.SongManager.GetSongNode",
            "RebirthCommon.Engine.Band..ctor",
            "RebirthClient.Gameplay.GameplayManager+<Start>d__192.MoveNext",
        ]
    );

    // What people try who know other mod loaders.
    let habits = folder.join("Habits.cs");
    fs::write(&habits, HABITS).unwrap();
    let dll = compiler.compile("Habits", "real", &[habits]);
    let manifest =
        support::sdk::manifest("tester.habits", &["Habits.dll"], "side = \"client\"", "");
    let checked = check_mod(
        &Mod::new(manifest, vec![load(&dll)]),
        &Context::new(&game, &WORLD.platform),
    );
    let problems = checked
        .diagnostics
        .iter()
        .filter(|problem| problem.severity != Severity::Note);
    let codes: Vec<_> = problems.map(|problem| problem.code.id).collect();
    assert_eq!(codes, ["PB2012", "PB2011", "PB3018"]);
}

const HABITS: &str = r#"
using Patchbay;
using RebirthClient.Common.Loading;
using UnityEngine;

public sealed class Habits : Mod
{
    protected override void OnLoad() => new GameObject().AddComponent<Glow>();

    [Before(typeof(LoadingScreen), nameof(LoadingScreen.UpdateStatusText))]
    static void Before(string localizationKey) => localizationKey = "mine";
}

class Glow : MonoBehaviour
{
    void Update() { }
}
"#;
