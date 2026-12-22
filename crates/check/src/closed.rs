//! What in the game leads out of it, and is therefore closed to mods.
//!
//! The game can do for a mod whatever the mod itself may not: it brings its own .NET and libraries for
//! files, HTTP, Steam and a hundred other things. So this is a list of what is open, as in
//! `framework.rs`, and a library nobody has looked at is closed. In the open parts single members are
//! closed by their name, and all others by what they take: nobody can list every function of the game
//! with a parameter `filePath`, least of all those of the next update.
//!
//! All names are those of the game, not of the bindings. `tests/game.rs` makes sure that they exist in
//! the real game, so that a rule does not silently stop working after an update.

use crate::framework;
use crate::types::Sig;
use patchbay_clr::MemberSig;
use patchbay_core::sandbox::WayOut::{self, Dynamic, Files, Native, Network, Process};
use patchbay_gameapi::{FieldDef, GameApi, MethodDef, SigId, TypeId, TypeSig, flags};

/// ECMA-335 `MethodAttributes.PInvokeImpl`.
const PINVOKE: u16 = 0x2000;
/// ECMA-335 `MethodImplAttributes.InternalCall`, for code of the engine that is written in C++.
const INTERNAL_CALL: u16 = 0x1000;
const PUBLIC: u16 = 6;

/// `.*` at the end stands for everything below as well. The longest match in both lists counts.
pub const OPEN_NAMESPACES: &[&str] = &[
    // Most of the game's own code is in none.
    "",
    "RebirthApiClient.*",
    "RebirthClient.*",
    "RebirthCommon.*",
    // The engine.
    "TMPro.*",
    "Unity.Cinemachine.*",
    "Unity.Mathematics.*",
    "UnityEngine",
    "UnityEngine.AI",
    "UnityEngine.Animations.*",
    "UnityEngine.Assertions",
    "UnityEngine.Audio",
    "UnityEngine.EventSystems",
    "UnityEngine.Events",
    "UnityEngine.Experimental.GlobalIllumination",
    "UnityEngine.Experimental.Rendering",
    "UnityEngine.InputSystem.*",
    "UnityEngine.Playables",
    "UnityEngine.Pool",
    "UnityEngine.Rendering.*",
    "UnityEngine.SceneManagement",
    "UnityEngine.Splines.*",
    "UnityEngine.Sprites",
    "UnityEngine.TextCore",
    "UnityEngine.TextCore.Text",
    "UnityEngine.Tilemaps",
    "UnityEngine.Timeline",
    "UnityEngine.U2D",
    "UnityEngine.UI.*",
    "UnityEngine.VFX",
    "UnityEngine.Video",
    // What the game is made with: tasks, tweens, cloth, lights, fog and instruments.
    "AtmosphericHeightFog",
    "Beautify.Universal",
    "ColorStudio",
    "CutsceneEngine",
    "Cysharp.Threading.Tasks.*",
    "DistantLands.Lumen",
    "EZhex1991.EZSoftBone",
    "EliteSDF.*",
    "Gilzoide.FlexUi",
    "MagicaCloth2",
    "MaterialTrack",
    "Minis",
    "PixelTea.BlobShadow",
    "PlasticBand.Controls",
    "PlasticBand.Devices",
    "PrimeTween",
    "RealBlend",
    "RipMuxiv.PlanarShadows",
    "ShinySSRR",
    "SmoothShakeFree",
    "SmoothShakePro",
    "VolumetricFogAndMist2",
    "VolumetricLights",
];

/// With everything below them, unless that is open. They would be closed without being listed, except
/// those in an open namespace, but the reason would be less clear.
pub const CLOSED_NAMESPACES: &[(&str, WayOut)] = &[
    ("Cysharp.Net", Network),
    ("Org.BouncyCastle", Network),
    ("RebirthClient.Common.Integration", Network),
    ("RebirthClient.Common.Quic", Network),
    ("Sentry", Network),
    ("Steamworks", Network),
    ("UnityEngine.AddressableAssets", Network),
    ("UnityEngine.Networking", Network),
    ("UnityEngine.ResourceManagement", Network),
    ("FMOD", Files),
    ("FMODUnity", Files),
    ("MiniEXR", Files),
    ("Unity.IO", Files),
    ("Unity.MemoryProfiler", Files),
    ("Unity.Profiling", Files),
    ("UnityEngine.Profiling", Files),
    ("UnityEngine.TextCore.LowLevel", Files),
    ("UnityEngine.Windows", Files),
    ("VRPanorama", Files),
    ("ZLogger", Files),
    ("HIDrogen", Native),
    ("Minis.Backend", Native),
    ("PlasticBand", Native),
    ("RebirthCommon.IO.Native", Native),
    ("SharpGameInput", Native),
    ("Unity.Burst", Native),
    ("Unity.Collections", Native),
    ("Unity.Jobs", Native),
    ("Unity.Microsoft.GDK", Native),
    ("Unity.XGamingRuntime", Native),
    ("UnityEngine.InputSystem.DualShock.LowLevel", Native),
    ("UnityEngine.InputSystem.HID", Native),
    ("UnityEngine.InputSystem.LowLevel", Native),
    ("UnityEngine.InputSystem.Switch.LowLevel", Native),
    ("UnityEngine.InputSystem.XInput.LowLevel", Native),
    ("UnityEngine.Jobs", Native),
    ("UnityEngine.LowLevel", Native),
    ("UnityEngineInternal", Native),
    ("Windows.Win32", Native),
    ("UnityEngine.InputSystem.Layouts", Dynamic),
    ("UnityEngine.UIElements", Dynamic),
];

/// In open namespaces. `*` stands for every member, and closes the type with all types in it.
pub const CLOSED_MEMBERS: &[(&str, &str, WayOut)] = &[
    // Libraries without a namespace.
    ("Interop", "*", Native),
    ("PolyfillExtensions", "*", Network),
    ("SentryExceptionExtensions", "*", Network),
    ("StereoPanorama", "*", Files),
    ("WriteEXR", "*", Files),
    ("UnityEngine.Application", "OpenURL", Process),
    (
        "UnityEngine.Application",
        "InvokeDeepLinkActivated",
        Process,
    ),
    ("UnityEngine.SystemInfo", "get_deviceName", Process),
    (
        "UnityEngine.SystemInfo",
        "get_deviceUniqueIdentifier",
        Process,
    ),
    // What the player says, and what is typed into other programs.
    ("RebirthClient.IMicrophoneDataProvider", "*", Process),
    ("RebirthClient.MicrophoneHelper", "*", Process),
    (
        "UnityEngine.InputSystem.InputDevice",
        "set_disabledWhileInBackground",
        Process,
    ),
    (
        "UnityEngine.InputSystem.InputDevice",
        "set_m_DeviceFlags",
        Process,
    ),
    (
        "UnityEngine.InputSystem.InputSettings",
        "set_backgroundBehavior",
        Process,
    ),
    (
        "UnityEngine.InputSystem.InputSettings",
        "set_m_BackgroundBehavior",
        Process,
    ),
    // Text fields copy and paste when they get the keys for it.
    ("UnityEngine.Event", ".ctor", Process),
    ("UnityEngine.Event", "set_type", Process),
    ("UnityEngine.TextEditingUtilities", "*", Process),
    ("UnityEngine.TextEditor", "*", Process),
    ("UnityEngine.TextSelectingUtilities", "*", Process),
    ("UnityEngine.UI.InputField", "KeyPressed", Process),
    ("UnityEngine.UI.InputField", "ProcessEvent", Process),
    ("TMPro.TMP_InputField", "KeyPressed", Process),
    ("TMPro.TMP_InputField", "ProcessEvent", Process),
    // Their folders have the name of the player's Windows account in them.
    ("UnityEngine.Application", "get_persistentDataPath", Files),
    ("UnityEngine.Application", "get_temporaryCachePath", Files),
    ("UnityEngine.AssetBundle", "*", Files),
    ("UnityEngine.AssetBundleCreateRequest", "*", Files),
    ("UnityEngine.AssetBundleRequest", "*", Files),
    ("UnityEngine.Cache", "*", Files),
    ("UnityEngine.Caching", "*", Files),
    ("UnityEngine.PlayerPrefs", "*", Files),
    (
        "UnityEngine.Rendering.ProbeVolumeStreamableAsset",
        "*",
        Files,
    ),
    (
        "RebirthClient.Common.Helpers.CriticalFileSection",
        "*",
        Files,
    ),
    ("RebirthClient.Common.Helpers.FileHelper", "*", Files),
    ("RebirthClient.Common.Song.AssetLoading", "*", Files),
    (
        "RebirthClient.Common.Helpers.AddressablesHelper",
        "*",
        Network,
    ),
    ("UnityEngine.InputSystem.InputRemoting", "*", Network),
    (
        "UnityEngine.InputSystem.RemoteInputPlayerConnection",
        "*",
        Network,
    ),
    ("UnityEngine.PlayerConnectionInternal", "*", Network),
    ("UnityEngine.RemoteConfigSettings", "*", Network),
    ("UnityEngine.RemoteSettings", "*", Network),
    ("UnityEngine.WWWForm", "*", Network),
    (
        "UnityEngine.InputSystem.InputDevice",
        "ExecuteCommand",
        Native,
    ),
    ("UnityEngine.NoAllocHelpers", "*", Native),
    // They fill, read or call things by names in a text.
    ("UnityEngine.JsonUtility", "*", Dynamic),
    ("UnityEngine.InputSystem.PlayerInput", "*", Dynamic),
    ("UnityEngine.SetupCoroutine", "*", Dynamic),
    ("UnityEngine.Events.ArgumentCache", "*", Dynamic),
    ("UnityEngine.Events.PersistentCall", "*", Dynamic),
    ("UnityEngine.Events.PersistentCallGroup", "*", Dynamic),
    ("UnityEngine.Events.UnityEventBase", "FindMethod", Dynamic),
    (
        "UnityEngine.Events.UnityEventBase",
        "GetValidMethodInfo",
        Dynamic,
    ),
];

/// Text that looks like a path and leads to things inside the game, such as controls and parts of a
/// scene. Everything in a namespace, a type, or one member of it.
pub const HARMLESS_PATHS: &[(&str, &str)] = &[
    ("RebirthClient.Common.Input.Actions", "*"),
    ("RebirthClient.Common.Input.Bindings", "*"),
    ("RebirthClient.Common.Input.Glyphs", "*"),
    ("RebirthClient.Common.Input.InputActionExtensions", "*"),
    ("UnityEngine.AnimationClip", "*"),
    ("UnityEngine.InputSystem", "*"),
    ("UnityEngine.Rendering.CoreUtils", "CreateEngineMaterial"),
    ("UnityEngine.Rendering.DebugUI", "*"),
    ("UnityEngine.Rendering.DebugManager", "*"),
    // Names of the source files that passes come from.
    ("UnityEngine.Rendering.RenderGraphModule", "*"),
    ("UnityEngine.Rendering.Universal.RenderGraphUtils", "*"),
    ("UnityEngine.Resources", "*"),
    ("UnityEngine.SceneManagement", "*"),
];

/// Words in the name of a text, or of a function that takes one.
const WORDS: &[(&str, WayOut)] = &[
    ("path", Files),
    ("paths", Files),
    ("filepath", Files),
    ("file", Files),
    ("files", Files),
    ("filename", Files),
    ("filenames", Files),
    ("folder", Files),
    ("folders", Files),
    ("directory", Files),
    ("directories", Files),
    ("dir", Files),
    ("url", Network),
    ("urls", Network),
    ("uri", Network),
    ("uris", Network),
    ("hostname", Network),
    ("endpoint", Network),
    ("command", Process),
    ("clipboard", Process),
    ("copy buffer", Process),
    ("executable", Process),
    ("method name", Dynamic),
    ("function name", Dynamic),
    ("class name", Dynamic),
    ("type name", Dynamic),
    ("assembly name", Dynamic),
];

/// How a mod refers to a member.
#[derive(Clone, Copy)]
pub enum Part<'a> {
    Method(&'a MethodDef),
    /// The bindings have two functions for a field.
    Get(&'a FieldDef),
    Set(&'a FieldDef),
}

/// Where a type leads that a mod only mentions, under the name the game has for it.
pub fn type_way_out(full_name: &str) -> Option<WayOut> {
    let (namespace, name) = split(full_name);
    if is_dotnet(namespace) {
        // The checks for .NET itself see how its functions are used, those for the game do not.
        let is_raw = namespace == "System.Runtime.InteropServices" && name.ends_with("Marshal");
        // `json.rs` only looks at the one of .NET itself.
        let is_reader = full_name == "System.Text.Json.JsonSerializer";
        return framework::known_type_way_out(full_name)
            .or(is_raw.then_some(Native))
            .or(is_reader.then_some(Dynamic));
    }
    let of_namespace = namespace_way_out(namespace);
    let of_type = || {
        let rule = CLOSED_MEMBERS
            .iter()
            .find(|(ty, member, _)| *member == "*" && is_in(full_name, ty));
        rule.map(|rule| rule.2)
    };
    let is_raw = || {
        name.split('+')
            .any(|part| part.starts_with("Native") || part.contains("Unsafe"))
    };
    of_namespace
        .or_else(of_type)
        .or_else(|| is_raw().then_some(Native))
}

/// Where a member leads. `signature` is the one in the bindings.
pub fn member_way_out(api: &GameApi, ty: TypeId, part: Part, signature: &Sig) -> Option<WayOut> {
    let full_name = &*api.full_name(ty).to_string();
    if let Some(way) = type_way_out(full_name) {
        return Some(way);
    }
    let name = part.name(api);
    let is_dotnet = is_dotnet(split(full_name).0);
    if is_dotnet {
        if full_name.starts_with("System.Text.Json.") && signature.generic_count > 0 {
            return Some(Dynamic);
        }
        let member = MemberSig::Method(signature.clone());
        if let Some(way) = framework::member_way_out(full_name, &name, &member) {
            return Some(way);
        }
    }
    match part {
        Part::Method(method) => {
            let is_public = method.flags & flags::MEMBER_ACCESS == PUBLIC;
            // The inside of .NET and of the engine relies on what its callers have checked.
            if is_dotnet && !is_public {
                return Some(Dynamic);
            }
            if takes_address(api, method) || !is_public && method.impl_flags & INTERNAL_CALL != 0 {
                return Some(Native);
            }
        }
        Part::Set(field) => {
            if is_dotnet && field.flags & flags::MEMBER_ACCESS != PUBLIC {
                return Some(Dynamic);
            }
            // Whoever can write an address decides where the game looks.
            if is_address(api, field.ty) {
                return Some(Native);
            }
        }
        Part::Get(_) => {}
    }
    if is_dotnet {
        return None;
    }
    let by_name = CLOSED_MEMBERS
        .iter()
        .find(|(ty, member, _)| *ty == full_name && is_named(&name, member));
    let by_name = by_name
        .map(|rule| rule.2)
        .or(gives_voice(&name).then_some(Process));
    by_name.or_else(|| text_way_out(api, full_name, &name, part))
}

/// Where a patch leads that does more than watch: what the game asks for then comes from the mod.
pub fn patch_way_out(
    api: &GameApi,
    ty: TypeId,
    method: &MethodDef,
    signature: &Sig,
) -> Option<WayOut> {
    let full_name = &*api.full_name(ty).to_string();
    let name = api.text(method.name);
    let answers_with_text = || {
        let word = holds_text(api, method.ret).then(|| find_word(name))?;
        word.filter(|_| !is_harmless(full_name, name))
    };
    member_way_out(api, ty, Part::Method(method), signature)
        .or_else(answers_with_text)
        .or_else(|| is_address(api, method.ret).then_some(Native))
}

/// Where a patch leads that only watches: it sees what the game sends and hears, and the values in
/// `sees`, which may be paths.
pub fn watch_way_out(
    api: &GameApi,
    ty: TypeId,
    method: &MethodDef,
    sees: &[String],
) -> Option<WayOut> {
    let full_name = &*api.full_name(ty).to_string();
    let name = api.text(method.name);
    let params = method
        .params
        .iter()
        .map(|param| (api.text(param.name), param.ty));
    let given = params.filter(|(name, _)| sees.iter().any(|seen| seen == name));
    let answer = sees
        .iter()
        .any(|seen| seen == "result")
        .then_some((name, method.ret));
    let of_texts = || {
        given
            .chain(answer)
            .filter(|(_, ty)| holds_text(api, *ty))
            .find_map(|(name, _)| find_word(name))
    };
    type_way_out(full_name)
        .filter(|way| matches!(way, Network | Process))
        .or(gives_voice(name).then_some(Process))
        .or_else(|| of_texts().filter(|way| *way != Dynamic && !is_harmless(full_name, name)))
}

/// Several classes pass on what the microphone records, all under the same name.
fn gives_voice(name: &str) -> bool {
    words(name).join(" ").contains("microphone data")
}

impl Part<'_> {
    /// A field has the names of its two functions, as a property would.
    fn name(self, api: &GameApi) -> String {
        match self {
            Self::Method(method) => api.text(method.name).to_owned(),
            Self::Get(field) => format!("get_{}", api.text(field.name)),
            Self::Set(field) => format!("set_{}", api.text(field.name)),
        }
    }
}

/// Texts for functions that look for something outside, going by the names people give them.
fn text_way_out(api: &GameApi, ty: &str, name: &str, part: Part) -> Option<WayOut> {
    if is_harmless(ty, name) {
        return None;
    }
    let word = find_word(name);
    let (given, answer): (Vec<_>, _) = match part {
        Part::Method(method) => (
            method
                .params
                .iter()
                .map(|param| (api.text(param.name), param.ty))
                .collect(),
            Some(method.ret),
        ),
        Part::Get(field) => (vec![], Some(field.ty)),
        Part::Set(field) => (vec![("", field.ty)], None),
    };
    let mut texts = given.iter().filter(|(_, ty)| holds_text(api, *ty));
    let by_type = |name: &str, ty: SigId| name == "type" && *api.sig(ty) == TypeSig::String;
    let of_texts = texts
        .clone()
        .find_map(|(name, ty)| find_word(name).or(by_type(name, *ty).then_some(Dynamic)));
    of_texts.or_else(|| {
        word.filter(|word| {
            // Whoever gets a list can fill it. A single text cannot be changed, but most folders of the
            // game have the name of the player's Windows account in them, and what somebody copied may be
            // a password.
            let is_told =
                |ty| holds_text(api, ty) && (*word != Dynamic || *api.sig(ty) != TypeSig::String);
            texts.next().is_some() || answer.is_some_and(is_told)
        })
    })
}

fn is_harmless(ty: &str, name: &str) -> bool {
    HARMLESS_PATHS.iter().any(|(place, member)| {
        let is_place = is_in(ty, place)
            || ty
                .strip_prefix(place)
                .is_some_and(|rest| rest.starts_with('.'));
        is_place && (*member == "*" || is_named(name, member))
    })
}

/// `filePath`, `m_FilePath` and `<FilePath>k__BackingField` all have the word `path`, `pathology` does not.
fn find_word(name: &str) -> Option<WayOut> {
    let words = format!(" {} ", words(name).join(" "));
    WORDS
        .iter()
        .find(|(word, _)| words.contains(&format!(" {word} ")))
        .map(|(_, way)| *way)
}

/// The words of a name, in small letters.
pub(crate) fn words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let letters: Vec<char> = name.chars().collect();
    for (at, letter) in letters.iter().enumerate() {
        let after = |found: fn(&char) -> bool| at > 0 && found(&letters[at - 1]);
        // `URLPath` is `URL` and `Path`.
        let ends_capitals = after(char::is_ascii_uppercase)
            && letters.get(at + 1).is_some_and(char::is_ascii_lowercase);
        if !letter.is_alphanumeric()
            || letter.is_uppercase()
                && (after(char::is_ascii_lowercase) || after(char::is_ascii_digit) || ends_capitals)
        {
            words.push(String::new());
        }
        if let Some(word) = words.last_mut().filter(|_| letter.is_alphanumeric()) {
            word.extend(letter.to_lowercase());
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

/// Unity splits its methods: `Load` calls `Load_Internal`, and that `Load_Internal_Injected`.
pub(crate) fn is_named(name: &str, member: &str) -> bool {
    name.strip_prefix(member)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
}

/// The type itself or one inside of it.
fn is_in(ty: &str, outer: &str) -> bool {
    ty.strip_prefix(outer)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('+'))
}

fn is_below(namespace: &str, start: &str) -> bool {
    namespace
        .strip_prefix(start)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn is_dotnet(namespace: &str) -> bool {
    ["System", "Microsoft", "Mono"]
        .iter()
        .any(|start| is_below(namespace, start))
}

/// Namespace and name with outer types.
fn split(full_name: &str) -> (&str, &str) {
    let outer = full_name.split('+').next().unwrap_or(full_name);
    outer.rfind('.').map_or(("", full_name), |at| {
        (&full_name[..at], &full_name[at + 1..])
    })
}

fn namespace_way_out(namespace: &str) -> Option<WayOut> {
    let open = OPEN_NAMESPACES
        .iter()
        .filter_map(|place| match place.strip_suffix(".*") {
            Some(start) => is_below(namespace, start).then_some((start.len(), None)),
            None => (namespace == *place).then_some((place.len(), None)),
        });
    let closed = CLOSED_NAMESPACES
        .iter()
        .filter(|(start, _)| is_below(namespace, start))
        .map(|(start, way)| (start.len(), Some(*way)));
    open.chain(closed)
        .max_by_key(|(length, _)| *length)
        .map_or(Some(Dynamic), |(_, way)| way)
}

/// Whether a method takes an address, which the caller has to get right, or is itself native.
fn takes_address(api: &GameApi, method: &MethodDef) -> bool {
    method.flags & PINVOKE != 0 || method.params.iter().any(|param| is_address(api, param.ty))
}

/// An address, a reference to one or a list of them.
fn is_address(api: &GameApi, id: SigId) -> bool {
    match api.sig(id) {
        TypeSig::Pointer(_) | TypeSig::FunctionPointer | TypeSig::IntPtr | TypeSig::UIntPtr => true,
        TypeSig::ByRef(inner) | TypeSig::Array(inner) | TypeSig::MultiArray(inner, _) => {
            is_address(api, *inner)
        }
        _ => false,
    }
}

/// Text, or something that consists of it.
fn holds_text(api: &GameApi, id: SigId) -> bool {
    let is_text =
        |id: SigId| matches!(api.sig(id), TypeSig::String | TypeSig::Char) || holds_text(api, id);
    match api.sig(id) {
        TypeSig::String => true,
        TypeSig::Named(ty) => {
            ["System.Uri", "System.Text.StringBuilder"].contains(&&*api.full_name(*ty).to_string())
        }
        TypeSig::Generic(_, arguments) => arguments.iter().any(|argument| is_text(*argument)),
        TypeSig::ByRef(inner) | TypeSig::Array(inner) | TypeSig::MultiArray(inner, _) => {
            is_text(*inner)
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_has_looked_at_is_closed() {
        assert_eq!(type_way_out("UnityEngine.GameObject"), None);
        assert_eq!(type_way_out("UnityEngine.NewThing.Reader"), Some(Dynamic));
        assert_eq!(type_way_out("SomeLibrary.Reader"), Some(Dynamic));
        assert_eq!(type_way_out("GlobalThing"), None);
        assert_eq!(type_way_out("RebirthClient.Menu.Page"), None);
        assert_eq!(
            type_way_out("RebirthClient.Common.Quic.Connection"),
            Some(Network)
        );
        assert_eq!(
            type_way_out("RebirthCommon.IO.Native.NativeSpan`1"),
            Some(Native)
        );
        assert_eq!(type_way_out("PlasticBand.Devices.Guitar"), None);
        assert_eq!(type_way_out("PlasticBand.LowLevel.Report"), Some(Native));
        assert_eq!(
            type_way_out("RebirthCommon.Lists.NativeList`1+Enumerator"),
            Some(Native)
        );
        assert_eq!(
            type_way_out("RebirthClient.Common.Helpers.FileHelper+<Save>d__4"),
            Some(Files)
        );
        assert_eq!(
            type_way_out("RebirthClient.Common.Helpers.FileHelperView"),
            None
        );
    }

    #[test]
    fn the_games_own_dotnet_follows_the_same_rules() {
        assert_eq!(type_way_out("System.IO.File"), Some(Files));
        assert_eq!(type_way_out("System.Collections.Generic.List`1"), None);
        assert_eq!(
            type_way_out("System.Runtime.InteropServices.MemoryMarshal"),
            Some(Native)
        );
        // It is not public in any .NET, so nobody has judged it.
        assert_eq!(
            type_way_out("System.Collections.Generic.SecretList"),
            Some(Dynamic)
        );
    }

    #[test]
    fn names_are_read_word_by_word() {
        assert_eq!(
            words("<FilePath>k__BackingField"),
            ["file", "path", "k", "backing", "field"]
        );
        assert_eq!(words("m_BaseURLOfAPI"), ["m", "base", "url", "of", "api"]);
        assert_eq!(words("systemCopyBuffer"), ["system", "copy", "buffer"]);
        assert_eq!(find_word("systemCopyBuffer"), Some(Process));
        assert_eq!(find_word("get_saveFolder"), Some(Files));
        assert_eq!(find_word("m_MethodName"), Some(Dynamic));
        assert_eq!(find_word("profile"), None);
        assert_eq!(find_word("curl"), None);
    }
}
