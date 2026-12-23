//! The one table of diagnostic codes. A code never changes its meaning and is never reused, because
//! people search for it on the web and scripts match on it.

use super::Severity::{self, Error, Note, Warning};
use std::fmt;

/// What `patchbay explain` shows.
#[derive(PartialEq, Eq)]
pub struct Code {
    /// `PB2002`
    pub id: &'static str,
    pub severity: Severity,
    pub title: &'static str,
    /// Why this is a problem, an example, and how to fix it.
    pub explanation: &'static str,
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.id)
    }
}

/// Looks a code up as people type it: `PB2002`, `pb2002` or `2002`.
pub fn find(text: &str) -> Option<&'static Code> {
    let text = text.trim().to_ascii_uppercase();
    let number = text.strip_prefix("PB").unwrap_or(&text);
    ALL.iter().copied().find(|code| &code.id[2..] == number)
}

macro_rules! table {
    ($($name:ident = $id:literal, $severity:ident, $title:literal, $explanation:literal;)*) => {
        /// One constant per code.
        pub mod codes {
            use super::*;
            $(
                #[doc = $title]
                pub static $name: Code = Code {
                    id: $id,
                    severity: $severity,
                    title: $title,
                    explanation: $explanation,
                };
            )*
        }
        /// Every code, in ascending order.
        pub static ALL: &[&Code] = &[$(&codes::$name),*];
    };
}

table! {
// ---- PB1xxx: manifest and package ----

MANIFEST_SYNTAX = "PB1001", Error, "patchbay.toml is not valid TOML",
"The manifest could not be read because its syntax is wrong. Text needs quotation marks, lists \
need square brackets, and each key may appear once.

    name = Fancy Highway        # wrong
    name = \"Fancy Highway\"      # right

The message points at the place where reading stopped; the mistake is there or just before it.";

MANIFEST_UNKNOWN_KEY = "PB1002", Error, "Unknown key in patchbay.toml",
"The manifest contains a key Patchbay does not know. Ignoring it would hide typing mistakes: a \
misspelt [conflicts] entry would silently do nothing.

    [mod]
    versoin = \"1.0.0\"           # did you mean `version`?

Correct the spelling or remove the key.";

MANIFEST_MISSING_KEY = "PB1003", Error, "A required key is missing in patchbay.toml",
"Every mod needs [mod] with id, name, version, description, authors, icon and readme, and [game] \
with patchbay. A [code] section needs main.

    [game]
    patchbay = \">=0.1, <0.2\"

Add the key named in the message.";

MANIFEST_WRONG_TYPE = "PB1004", Error, "A value in patchbay.toml has the wrong type",
"The key exists, but its value is of another kind than expected, for example a single text where a \
list belongs.

    authors = \"Ann\"             # wrong
    authors = [\"Ann\"]           # right";

MOD_ID = "PB1005", Error, "Invalid mod id",
"A mod id is `author.name`. Both sides start with a lower-case letter and continue with lower-case \
letters, digits or underscores, 2 to 32 characters each. The id is permanent: other mods, settings \
and saved data refer to it.

    id = \"Ann.Fancy-Highway\"    # wrong
    id = \"ann.fancy_highway\"    # right";

VERSION = "PB1006", Error, "Invalid version",
"Versions follow Semantic Versioning: three numbers, optionally a pre-release label. Raise the \
first number when other mods that use yours have to change, the second for new features, the third \
for fixes. Build metadata (`+...`) is refused because two versions that differ only in it would \
count as the same version.

    version = \"1.2\"             # wrong
    version = \"1.2.0\"           # right
    version = \"1.2.0-beta.1\"    # right, a pre-release";

REQUIREMENT = "PB1007", Error, "Invalid version requirement",
"A requirement says which versions are acceptable, always with an explicit operator. A comma means \
\"and\", `*` accepts everything. A bare version is refused because some tools read it as \"exactly\" \
and others as \"or compatible\".

    \"ann.noteskins\" = \"1.2\"          # refused: unclear
    \"ann.noteskins\" = \">=1.2, <2\"    # 1.2 or newer, but not 2
    \"ann.noteskins\" = \"^1.2\"         # the same, shorter
    \"ann.noteskins\" = \"~1.2\"         # 1.2.x only
    \"ann.noteskins\" = \"=1.2.0\"       # exactly this one";

TEXT_LENGTH = "PB1008", Error, "A text is empty, too long or contains control characters",
"Names and descriptions appear in lists and must fit there: name 1 to 64 characters, description 1 \
to 200 on one line, at most 16 authors with 1 to 64 characters each, reasons up to 200. Put longer \
texts into the readme.";

WEBSITE = "PB1009", Error, "Invalid website address",
"`website` is shown as a link, so it must be a complete https address.

    website = \"example.org/mod\"            # wrong
    website = \"https://example.org/mod\"    # right";

TAG = "PB1010", Error, "Unknown tag",
"Tags come from a fixed list so that players can filter by them: audio, charts, content, controls, \
fix, gameplay, library, practice, stage, tools, ui, visual. At most 5 per mod.

    tags = [\"visuals\"]          # wrong
    tags = [\"visual\"]           # right";

ABILITIES = "PB1011", Error, "A mod asks for more than the game",
"Mods run in a sandbox: they can change the game and reach nothing else on the computer. There is \
nothing to ask for, so the list stays empty or goes away. Only the sites a mod connects to are listed, \
under [internet].

    abilities = [\"files\"]       # wrong
    abilities = []              # right

For its own files a mod has ReadContentText, ReadDataText and WriteDataText.";

FILE_PATH = "PB1012", Error, "Invalid file path in patchbay.toml",
"Paths are relative to the folder of the manifest, use `/`, and may not leave the folder. Names \
Windows reserves (con, nul, com1, ...) are not possible. `icon` must be a .png, `readme` a .md and \
code a .dll file.

    icon = \"..\\\\art\\\\icon.png\"    # wrong
    icon = \"icon.png\"            # right";

SELF_REFERENCE = "PB1013", Error, "Contradictory entries about the same mod",
"A mod cannot depend on or conflict with itself, and another mod can be listed in only one of \
[dependencies], [optional] and [conflicts]. To exclude some versions of an optional mod, put the \
range into [optional]: the mod is then only accepted in these versions.

    [optional]
    \"ann.stats\" = \">=0.3\"      # absent, or 0.3 and newer";

BUILD_ID = "PB1014", Error, "Invalid game build in patchbay.toml",
"`builds` lists the game builds you tested. `patchbay bindings` prints the id of the installed one. \
It is information for players and does not restrict anything.

    builds = [\"0efd7202b22a-e9e01f31ca0a\"]";

LICENSE = "PB1015", Error, "Invalid licence expression",
"`license` takes an SPDX expression, so that programs can read it. Leave the key out if you have \
not decided.

    license = \"MIT License\"        # wrong
    license = \"MIT\"                # right
    license = \"MIT OR Apache-2.0\"  # right";

MANIFEST_NOT_FOUND = "PB1016", Error, "No patchbay.toml found",
"A mod folder has a file named patchbay.toml at its top. Check that you gave the right folder, or \
create a new mod with `patchbay new`.";

SIDE = "PB1017", Error, "Unknown side",
"`side` says who needs the mod when friends play together. `client`: only the player who wants it, \
for looks, sounds and menus. `lobby`: everybody in the party, for anything that changes notes, \
charts, scoring, health or speed. Without the key a mod is `client`.

    side = \"server\"    # wrong
    side = \"lobby\"     # right";

HOST = "PB1018", Error, "Invalid site under [internet]",
"A mod can only connect to the sites in patchbay.toml, and players see them before they install it. \
Write 1 to 10 exact names, without https://, port or path. `*`, addresses made of numbers and names \
of computers at home are not possible.

    [internet]
    hosts = [\"https://api.twitch.tv/helix\"]                  # wrong
    hosts = [\"api.twitch.tv\", \"irc-ws.chat.twitch.tv\"]      # right";

PACKAGE_DAMAGED = "PB1101", Error, "The file is not a usable Patchbay package",
"A .patchbay file is a zip archive in the strict form `patchbay pack` writes. This one is \
truncated, damaged, or was made with another program. Download it again; authors create packages \
with `patchbay pack` instead of zipping a folder.";

PACKAGE_PATH = "PB1102", Error, "Unsafe path in the package",
"Files in a package may only have relative paths with `/`. Absolute paths, `..`, reserved Windows \
names, names ending in a dot or space, and characters Windows does not allow are refused, because \
such a file could end up outside the mod's folder. The path may have at most 140 characters.

If you made this package, rename the file. If you downloaded it, do not use it.";

PACKAGE_DUPLICATE = "PB1103", Error, "Two files in the package have the same name",
"Windows does not distinguish upper and lower case, so `Skin.png` and `skin.png` would overwrite \
each other. The same goes for a file and a folder with one name. Rename one of them.";

PACKAGE_TOO_LARGE = "PB1104", Error, "The package is too large",
"A package may contain at most 512 MiB unpacked and 10000 files. The limit also applies to what is \
actually unpacked, whatever the file claims about its size. Compress images and audio or split the \
content into several mods.";

PACKAGE_FORBIDDEN_FILE = "PB1105", Error, "This kind of file is not allowed in a package",
"Programs, scripts, shortcuts and installers do not belong into a mod: the game cannot use them, \
and a double click would run them. This is checked by name and by content, so renaming an .exe does \
not help. Remove the file from the mod's folder.";

PACKAGE_MISSING_FILE = "PB1106", Error, "A file named in patchbay.toml is missing",
"The manifest names a file, for example the icon or the main DLL, that is not in the package.

    [code]
    main = \"FancyHighway.dll\"   # must exist next to patchbay.toml

Build the mod first, and check the spelling including upper and lower case.";

PACKAGE_UNLISTED_DLL = "PB1107", Error, "The package contains a DLL the manifest does not list",
"Every DLL is code the player has to trust, so each one is named in the manifest.

    [code]
    main = \"FancyHighway.dll\"
    libraries = [\"Tweening.dll\"]

Add it to `libraries`, or remove it. Do not ship Patchbay.dll, StageTour.dll or files of the game; \
they exist on the player's computer already.";

PACKAGE_NATIVE_DLL = "PB1108", Error, "A DLL in the package is not a .NET assembly",
"Only .NET assemblies can be loaded and checked. A native DLL (C, C++, Rust) or a damaged file is \
refused. If a library brings a native part, look for a managed alternative.";

PACKAGE_ICON = "PB1109", Error, "The icon does not fit",
"The icon must be a PNG of exactly 256x256 pixels and at most 512 KiB. Scale it with an image \
editor and export it as PNG; renaming a .jpg is not enough.";

PACKAGE_README = "PB1110", Error, "The readme cannot be used",
"The readme is a Markdown text in UTF-8, at most 1 MiB. Save it as UTF-8 in your editor and link to \
images instead of embedding them.";

PACKAGE_CONTENTS = "PB1111", Error, "The package does not match its own list of files",
"manifest.json inside the package lists the SHA-256 of every file and repeats the manifest. \
Something was added, removed or changed after packing. Download the package again. Authors: change \
the source folder and run `patchbay pack` again instead of editing the package.";

PACKAGE_LINK = "PB1112", Error, "The package contains a link",
"Symbolic links and other special files are refused, because they could point anywhere on the \
player's computer. Replace the link with the file itself.";

// ---- PB2xxx: use of the game's API ----

TYPE_MISSING = "PB2001", Error, "The game has no such type",
"The mod uses a type that does not exist in this build of the game. It was renamed, moved or \
removed by an update, or the mod was built against bindings of another build.

    typeof(ScoreManager)        # gone since the last update

Run `patchbay bindings` to create current bindings, build again, and follow the compiler errors.";

MEMBER_MISSING = "PB2002", Error, "The type has no such member",
"The type exists, but not the method, field, property or enum member the mod uses. Using nameof \
instead of text lets the compiler find this first.

    [After(typeof(LoadingScreen), \"Shwo\")]                     # found by the checker
    [After(typeof(LoadingScreen), nameof(LoadingScreen.Shwo))]  # found by the compiler";

SIGNATURE_CHANGED = "PB2003", Error, "A method has other parameters or another return type now",
"A method of this name exists, but its signature differs from the one the mod was built against. \
Calling it anyway would pass wrong data, so the mod is not loaded. Create current bindings, build \
again and adapt the call. The message lists the signatures that exist.";

ENUM_VALUE_CHANGED = "PB2004", Error, "An enum member has another value now",
"The C# compiler writes the number of an enum member into the mod. If an update inserts a member, \
the old number means something else, and the mod would silently do the wrong thing.

    Difficulty.Expert   # was 3 when the mod was built, is 4 in this build

The source code is usually fine: create current bindings and build again.";

CONSTANT_CHANGED = "PB2005", Error, "A constant has another value now",
"The C# compiler copies constants into the mod, so the mod still uses the old value. Create current \
bindings and build again.";

FIELD_CHANGED = "PB2006", Error, "A field has another type now",
"The field exists, but its type changed, so reading it as the old type would give garbage. Create \
current bindings, build again and adapt the code that uses the field.";

TYPE_CHANGED = "PB2007", Error, "A type is of another kind now",
"A class became a struct, a struct became an enum, or the number of generic parameters changed. \
Such types are passed differently, so the mod has to be built again with current bindings.";

STATIC_CHANGED = "PB2008", Error, "A member is static now, or no longer static",
"The member exists, but it needs an object now, or no longer takes one. Create current bindings, \
build again and adapt the call.";

OTHER_BUILD = "PB2009", Note, "The mod was built against another build of the game",
"This is only information. Mods find everything by name, so they often survive an update; whatever \
no longer fits is reported on its own.";

MOD_API_MISSING = "PB2010", Error, "This version of Patchbay does not have what the mod uses",
"The mod calls something in Patchbay.dll or Patchbay.Game.dll that this version does not contain. \
Update Patchbay. Authors: raise the lower bound under [game].

    [game]
    patchbay = \">=0.2, <0.3\"";

OWN_TYPE_IN_GAME = "PB2011", Error, "The game cannot use a type of a mod",
"Generic methods and types of the game only work with what the game itself knows. A type of a mod \
exists for .NET alone, so such a call throws. `Is`, `As`, `Cast`, `Box` and `Unbox` of an object ask \
the game as well.

    player.AddComponent<Glow>();        // wrong if Glow is a class of the mod
    var glows = new List_1<Glow>();     // wrong, a list of the game
    var glows = new List<Glow>();       // right, the list of .NET
    if (page.Is<Glow>()) ...            // wrong
    if (page is Glow) ...               // right

Unity calls nothing in classes of a mod. For work in every frame use `Events.Update` of the mod \
class, and `StartCoroutine` for something that takes a while.";

OWN_CLASS_OF_GAME = "PB2012", Warning, "A class of the mod derives from a class of the game",
"The game does not know the class. `new Glow()` makes an ordinary object of the base class, and the \
game never calls a method that Glow adds or overrides, not even Update or Awake.

    class Glow : MonoBehaviour { void Update() { } }    // never runs

For work in every frame use `Events.Update` of the mod class, and `StartCoroutine` for something \
that takes a while. To change what a class of the game does, patch its methods. To keep something \
together with an object of the game, put both into an ordinary class.";

// ---- PB3xxx: patches ----

PATCH_TARGET_MISSING = "PB3001", Error, "The patched method does not exist",
"A patch names a method the game does not have. Use nameof so that the compiler checks the name, \
and look the method up with `patchbay api`.

    [After(typeof(LoadingScreen), nameof(LoadingScreen.UpdateStatusText))]";

PATCH_TARGET_AMBIGUOUS = "PB3002", Error, "Several methods fit the patch",
"The method has overloads and the patch does not say which one it means. List the parameter types.

    [After(typeof(StarsContainer), nameof(StarsContainer.Initialize))]                # which one?
    [After(typeof(StarsContainer), nameof(StarsContainer.Initialize), typeof(int))]   # this one";

PATCH_TARGET_SHARED = "PB3003", Error, "The method shares its code with other methods",
"The game's compiler merges methods whose machine code is identical, typically very short ones. A \
patch would then act on all of them, in unrelated parts of the game. Patch a method that calls this \
one, or one that is called by it, instead. The message says how many methods share the code.";

PATCH_TARGET_NO_CODE = "PB3004", Error, "The method has no code to patch",
"The method is abstract, belongs to an interface, is implemented outside the game code, or was \
removed because nothing uses it. Patch the class that implements it.

    [Before(typeof(ILoadingRoutine), nameof(ILoadingRoutine.Begin))]    # an interface has no code
    [Before(typeof(LoadVenueRoutine), nameof(LoadVenueRoutine.Begin))]  # this has";

PATCH_TARGET_GENERIC = "PB3005", Error, "Generic methods cannot be patched",
"Generic methods, and methods of generic types, exist in several compiled forms, so there is no \
single place to patch. Patch a method that is not generic and calls it.";

PATCH_UNKNOWN_PARAMETER = "PB3006", Error, "The patched method has no parameter of this name",
"Patch parameters are matched by name with those of the target. `self` is the object, `result` the \
return value and `original` the replaced method.

    // target: void UpdateStatusText(string localizationKey, bool isInitialLoad)
    static void Before(LoadingScreen self, string text)               // wrong
    static void Before(LoadingScreen self, string localizationKey)    // right";

PATCH_PARAMETER_TYPE = "PB3007", Error, "A patch parameter has the wrong type",
"The parameter has the right name but not the type of the target's parameter. Use exactly the same \
type; add `ref` if the patch wants to change the value.

    // target: void SetSpeed(float speed)
    static void Before(ref int speed)      // wrong
    static void Before(ref float speed)    // right";

PATCH_SKIP_WITHOUT_RESULT = "PB3008", Error, "A patch may skip a method but gives no result",
"The patch returns Flow, so it can skip the original. The target returns a value, and the caller \
needs one even then. Take `ref result` and set it before returning Flow.Skip, or return void if the \
patch never skips.

    static Flow Before(Band self, ref int result) { result = 0; return Flow.Skip; }";

PATCH_TWO_REPLACEMENTS = "PB3009", Error, "Two mods replace the same method",
"Only one replacement can be in charge of a method. With two, the second one only runs if the first \
calls original.Invoke(). Disable one of the mods. Authors: use [Before] or [After] when the \
original should still run, they combine well.";

PATCH_NOT_STATIC = "PB3010", Error, "Patch methods must be static",
"There is no object a patch could belong to. Make the method static; the patched object arrives as \
the parameter `self`.

    [After(typeof(LoadingScreen), nameof(LoadingScreen.Show))]
    static void AfterShow(LoadingScreen self) { }";

PATCH_RETURN_TYPE = "PB3011", Error, "The patch method has the wrong return type",
"[Before] returns void or Flow, [After] returns void, and [Replace] returns exactly what the \
replaced method returns.";

PATCH_RESULT = "PB3012", Error, "`result` cannot be used here",
"`result` is the return value of the patched method. It exists in [After], and in [Before] as `ref \
result` for a patch that may skip the original. A method that returns void has none.";

PATCH_ORIGINAL = "PB3013", Error, "`original` cannot be used here or has the wrong type",
"`original` runs the method a [Replace] stands in for. Only [Replace] has it, as `Original` for \
methods that return void, else as `Original<T>` with the method's return type.

    [Replace(typeof(X), nameof(X.M))]
    static int Instead(Original<int> original, X self) => original.Invoke() + 1;";

PATCH_SELF = "PB3014", Error, "`self` cannot be used here or has the wrong type",
"`self` is the object the patched method was called on. Static methods have none; otherwise its \
type is the type that declares the method.";

PATCH_TARGET_OUTSIDE = "PB3015", Error, "Only methods of the game can be patched",
"The type in the attribute is not part of StageTour.dll. Patchbay, .NET and other mods cannot be \
patched; use their events and settings instead.";

PATCH_GENERIC_METHOD = "PB3016", Error, "Patch methods cannot be generic",
"Patchbay calls the patch itself and could not know the type arguments. Move the patch into a class \
that is not generic and remove its type parameters.";

PATCH_ATTRIBUTE = "PB3017", Error, "The patch attribute cannot be understood",
"A patch attribute takes the type, the method's name and, to pick an overload, the parameter types. \
Something is missing, or a type is null.

    [Before(typeof(StarsContainer), nameof(StarsContainer.Initialize), typeof(int))]";

PATCH_CHANGES_COPY = "PB3018", Warning, "A patch writes to a parameter that is only a copy",
"Without `ref`, a patch gets copies of the values. Writing to one changes nothing in the game, and \
`original.Invoke()` does not see it either.

    // target: void UpdateStatusText(string localizationKey, bool isInitialLoad)
    static void Before(string localizationKey) => localizationKey = \"mine\";        // no effect
    static void Before(ref string localizationKey) => localizationKey = \"mine\";    // right

This is also true for the structs of the game that are classes in C#: `result.Score *= 2` needs \
`ref` as well.

If only the patch itself needs the new value, put it into a variable of its own.";

// ---- PB4xxx: the sandbox and safety ----

OUTSIDE_FILES = "PB4001", Error, "The mod reaches for files outside the game",
"Mods run in a sandbox, in which there are no files but their own. This is about files, folders and \
the Windows registry, through .NET or through the game. Use the functions of the mod class instead. \
They only reach the mod's own folders:

    ReadContentText, ReadContentBytes      // files in the folder `content` of the mod
    ReadDataText, ReadDataBytes            // files the mod wrote before
    WriteDataText, WriteDataBytes

`Settings` remembers values the player can change.";

OUTSIDE_NETWORK = "PB4002", Error, "The mod goes to the internet without Patchbay",
"HttpClient, sockets and the network functions of the game could connect to anything, so they are \
closed to mods. Use `Internet` of the mod class. It connects to the sites that patchbay.toml lists, \
and players see these before they install the mod:

    [internet]
    hosts = [\"api.twitch.tv\"]";

OUTSIDE_NATIVE = "PB4003", Error, "The mod uses native code or raw memory",
"P/Invoke, pointers, unsafe code, Marshal and loading libraries get around every other rule of the \
sandbox. Use arrays, Span<T> and the types of the mod API. `stackalloc` is fine if the result is a \
Span<T>. If the message names code you did not write, it is in a library you ship: look for one that \
is plain C#.";

OUTSIDE_DYNAMIC = "PB4004", Error, "The mod uses something that is closed to mods",
"Reflection, `dynamic`, code generated while the mod runs, and functions that call or create things \
by name could reach anything, and no check can see what. Use the types of StageTour.dll directly: \
private parts of the game are public there.

Of .NET and of the libraries in the game, only those are open that are known to stay inside the game. \
If you need another one that does, open an issue.";

OUTSIDE_PROCESS = "PB4005", Error, "The mod reaches for other programs or devices",
"The code could start programs, open addresses in the browser, use the clipboard or listen to the \
microphone. Mods run in a sandbox and cannot. If players should visit a page, ask them \
with Game.UI.AskToOpen: Patchbay shows the address and opens it if they agree.";

INTERNET_UNDECLARED = "PB4006", Error, "The mod uses the internet, but lists no sites",
"Players see where a mod connects to before they install it, so patchbay.toml has to say it. Patchbay \
refuses every other site while the mod runs.

    [internet]
    hosts = [\"api.twitch.tv\", \"irc-ws.chat.twitch.tv\"]";

INTERNET_UNUSED = "PB4007", Warning, "The mod lists sites, but does not use the internet",
"Nothing in the code uses `Internet` of the mod class. Players would see a list of sites for no \
reason, so remove [internet] from patchbay.toml.";

NATIVE_CODE = "PB4010", Error, "A DLL contains native code",
"The DLL is a mixed assembly (C++/CLI) or was compiled ahead of time. Its machine code cannot be \
checked. Compile it as plain IL: set the platform to AnyCPU and turn off ReadyToRun.";

DLL_UNREADABLE = "PB4011", Error, "A DLL cannot be read",
"The file is damaged, or was altered by an obfuscator or packer so that its contents cannot be \
checked. Ship the DLL as the compiler produced it.";

FRAMEWORK_MISSING = "PB4012", Error, "This part of .NET is not available in the game",
"Patchbay only brings the parts of .NET that make sense in a game. Windows Forms, for example, is not \
there: the game draws the user interface. What leads out of the game, such as sockets, is not \
there either.";

MOD_CLASS_MISSING = "PB4013", Error, "The main DLL contains no mod class",
"Patchbay looks for one public class that derives from Mod.

    public sealed class FancyHighway : Mod
    {
        protected override void OnLoad() => Log.Info(\"hello\");
    }

If the class exists, check that [code] main names the right DLL.";

MOD_CLASS_SEVERAL = "PB4014", Error, "The main DLL contains more than one mod class",
"Exactly one class may derive from Mod, otherwise it would be unclear which one to start. Merge \
them, or make the others ordinary classes that OnLoad creates.";

MOD_CLASS_UNUSABLE = "PB4015", Error, "The mod class cannot be created",
"The class that derives from Mod must be public, not abstract and not generic, and must have a \
public constructor without parameters. Do the work in OnLoad: when the constructor runs, the game \
engine is not ready.";

REFERENCE_MISSING = "PB4016", Error, "The mod uses a DLL that will not be there",
"The code refers to an assembly that is not in the package, not part of Patchbay and not provided \
by a dependency. Ship it and list it, or add the mod that provides it.

    [code]
    libraries = [\"Tweening.dll\"]";

FAIR_PLAY = "PB4017", Error, "The mod touches something Patchbay keeps out of reach",
"Leaderboards, achievements, unlocks, purchases, online play and the encrypted songs are off limits, \
so that mods stay welcome and other players are not cheated. Remove this part of the mod.";

EARLY_CODE = "PB4018", Error, "Code runs before the game engine is ready",
"A module initialiser runs as soon as the DLL is loaded, before OnLoad. Calling the game there \
crashes it. Move the code to OnLoad.";

ASSEMBLY_NAME = "PB4019", Error, "The DLL has a name that is already taken",
"The assembly is called like a part of .NET, Patchbay, the game's bindings or a DLL of another mod. \
Only one of them could be loaded. Choose a name of your own, for example AuthorName.ModName.";

TARGET_FRAMEWORK = "PB4020", Error, "The DLL was built for a newer .NET",
"Patchbay brings its own .NET 10. Set <TargetFramework>net10.0</TargetFramework> and build again.";

SIDE_TOO_SMALL = "PB4021", Error, "A client mod changes what is played",
"The mod says that only its own player needs it, but it changes notes, charts, scoring, health or \
speed. In a party, friends without the mod would then play a different game without knowing. Set \
`side = \"lobby\"` in [mod]: Patchbay then uses the mod in a party only if everybody has it.";

SIDE_TOO_LARGE = "PB4022", Warning, "A lobby mod does not seem to need the whole party",
"The mod says that everybody in the party needs it, but nothing in it changes what is played. With \
`side = \"client\"` it would also work in parties where only you have it.";

// ---- PB5xxx: dependencies and instance ----

NO_SOLUTION = "PB5001", Error, "These mods cannot be installed together",
"The requirements of the mods contradict each other, or no version fits this Patchbay. The message \
shows the chain that leads to the contradiction:

    Fancy Highway 1.2.0 needs Noteskins >=2, but Retro Pack 0.9.0 needs Noteskins <2

Remove one of the mods, or accept an older version of it. Authors can help by allowing wider \
ranges.

A mod from a file may also need a mod that is not there. Add the file of that one first.";

MOD_NOT_FOUND = "PB5002", Error, "The mod is not in the registry",
"No mod with this id is known. Check the spelling, or refresh the list of mods. If a mod depends on \
it, its author has to correct the manifest.";

DEPENDENCY_CYCLE = "PB5003", Error, "Mods depend on each other in a circle",
"Each mod is loaded after the mods it needs, which is impossible in a circle. The authors can solve \
it by moving the shared part into a third mod, or by making one side [optional].";

MOD_REVOKED = "PB5004", Error, "The mod was withdrawn for safety",
"The registry marked this version as harmful or badly broken. It is not started. Update the mod, or \
remove it; the reason is in the message. If it says the mod was malicious, consider what it could \
reach: mods run with the rights of your Windows account.";

MOD_INCOMPATIBLE = "PB5005", Error, "The mod does not work with this build of the game",
"The automatic check or the author found that this version does not fit the installed game. Look for \
an update, or disable the mod until there is one.";

MOD_DISABLED = "PB5006", Error, "A mod needs another one that is disabled",
"Enable the mod that is needed, or disable the one that needs it as well.";

MOD_NOT_INSTALLED = "PB5007", Error, "The mod is not in this instance",
"The change refers to a mod you did not add yourself. Mods that were only added because another mod \
needs them disappear with that mod. `patchbay list` shows both kinds.";

MOD_CONFLICT = "PB5008", Error, "Two enabled mods conflict",
"One of the mods declares that it does not work together with the other. The message has the \
author's reason. Disable one of them.";

MOD_DAMAGED = "PB5009", Error, "The files of a mod were changed",
"The unpacked files no longer match the package they came from: a file is missing, changed or was \
added. The mod is not started. Repair the instance to download it again. If this keeps happening, \
look for a program that changes or deletes the files, for example a virus scanner.";

INSTANCE_NAME = "PB5010", Error, "Invalid instance name",
"Instance names have 1 to 64 lower-case letters, digits, `-` and `_`, because the name is part of \
file names and of the game's command line. Names Windows reserves, such as `con`, are not possible.

    co-op_2";

INSTANCE_EXISTS = "PB5011", Error, "An instance with this name exists already",
"Choose another name, or delete or rename the existing instance first.";

INSTANCE_MISSING = "PB5012", Error, "There is no such instance",
"Check the spelling; `patchbay instance list` shows all of them.";

INSTANCE_FILE = "PB5013", Error, "An instance file is damaged",
"instance.toml or patchbay.lock cannot be read. If you edited it, undo the change. patchbay.lock is \
written by Patchbay and can be deleted; the next change of the instance creates it again, possibly \
with newer versions.";

INSTANCE_CHANGED = "PB5014", Error, "The instance was changed in the meantime",
"Between showing the plan and applying it, another program changed the instance. Nothing was done. \
Plan the change again.";

LOCAL_MOD = "PB5015", Error, "A local mod cannot be found",
"The instance contains a mod from a folder or file on this computer, and it is no longer there. \
Remove the mod or put the folder back.";

SHARE_FILE = "PB5016", Error, "The shared instance cannot be read",
"The text is not an instance exported by Patchbay, or it comes from a newer version. Copy the whole \
text, or update Patchbay.";

PATCHBAY_VERSION = "PB5017", Error, "The mod needs another version of Patchbay",
"The mod was written for another version of the mod API. Update Patchbay or the mod. Authors state \
the versions they support:

    [game]
    patchbay = \">=0.1, <0.2\"";

LOAD_ORDER = "PB5018", Note, "Two mods would like to be loaded before each other",
"Both mods can use each other optionally. Only one can come first, so one of them does not see the \
other. Nothing needs to be done.";

LOCK_OUTDATED = "PB5019", Error, "The instance is not completely installed",
"The installed mods do not match what the instance asks for: something is missing or was edited by \
hand. Repair the instance, which computes and installs what is missing.";

REGISTRY_UNREACHABLE = "PB5101", Error, "The registry cannot be reached",
"There is no connection, or the server answered with an error. Mods that are already installed \
still work. Check the connection and try again later.";

REGISTRY_SIGNATURE = "PB5102", Error, "The registry's signature is wrong",
"The list of mods is signed, and the signature does not belong to the key this Patchbay trusts. The \
data was changed on the way, for example by a proxy, or the address belongs to another registry. \
Nothing was used. Try another network; if it persists, report it.";

REGISTRY_EXPIRED = "PB5103", Error, "The registry's data is out of date",
"Signed data is only valid for some days, so that nobody can hide a withdrawn mod by showing an old \
list. Check the date and time of your computer first. If they are right, the registry has to be \
updated by its maintainers. Installed mods still work.";

REGISTRY_ROLLBACK = "PB5104", Error, "The registry shows older data than before",
"This computer has already seen newer signed data. An older list could hide that a mod was \
withdrawn, so it is refused. A cache between you and the server may be behind: try again later.";

REGISTRY_HASH = "PB5105", Error, "A download does not match its expected contents",
"The SHA-256 of the file differs from the one in the signed list. The download was damaged or \
changed, or the registry was being updated at this moment. The file was discarded. Try again.";

REGISTRY_FORMAT = "PB5106", Error, "The registry's data cannot be understood",
"The registry uses a format this version of Patchbay does not know, or a file is malformed. Update \
Patchbay; if that does not help, tell the maintainers of the registry.";

REGISTRY_TOO_LARGE = "PB5107", Error, "The registry sent more data than allowed",
"The download was stopped because the file is larger than it can be. This is a mistake of the \
server or an attempt to fill your disk.";

REGISTRY_ADDRESS = "PB5108", Error, "The registry address is not allowed",
"Registries are reached by https, so that nobody on the way can see or change what you download. \
Exceptions are http to your own computer, and a local folder.

    https://mods.example.org/v1/
    http://localhost:8000/v1/
    C:\\registry\\v1";

REGISTRY_REFUSED = "PB5109", Error, "The registry does not accept the change",
"A published version never changes, because other people already rely on its contents. Raise the \
version number to publish something new. Versions can be yanked (no longer offered) or revoked (no \
longer started).";

// ---- PB6xxx: installation and environment ----

FILE_ACCESS = "PB6001", Error, "A file cannot be read or written",
"Windows refused access to a file. Common reasons: the disk is full, the file is open in another \
program, a virus scanner blocks it, or the folder needs administrator rights. The message contains \
the path and what Windows said.";

CANCELLED = "PB6002", Note, "Cancelled",
"You stopped the operation. Nothing was changed; finished downloads are kept for the next time.";

STEAM_NOT_FOUND = "PB6003", Error, "Steam was not found",
"Patchbay starts the game through Steam and asks Steam where it is installed. Install Steam and \
start it once.";

GAME_NOT_FOUND = "PB6004", Error, "STAGE TOUR was not found",
"Steam does not list the game as installed. Install it in Steam. If you moved the folder by hand, \
use Steam's own function under Properties > Installed Files > Move. Steam also starts the game for \
Patchbay, so a folder you choose yourself has to be the one Steam uses.";

GAME_NOT_READY = "PB6005", Error, "Steam has not finished installing the game",
"The game is being downloaded, updated or verified. Files would change under the mods. Wait until \
Steam shows the game as ready to play.";

GAME_RUNNING = "PB6006", Error, "The game is running",
"This is only possible while the game is closed, because Windows locks the files it uses. Quit the \
game and try again.";

FOREIGN_PROXY = "PB6007", Error, "The game folder contains a version.dll from another program",
"Patchbay needs the file name version.dll, and the existing file does not come from Patchbay. It may \
belong to another mod loader or a tool such as a frame rate limiter. Patchbay does not overwrite \
it. Remove it with the program it came from, or delete it if you know it is not needed.";

OTHER_MOD_LOADER = "PB6008", Warning, "Another mod loader is installed",
"BepInEx, MelonLoader and similar loaders change the same functions of the game as Patchbay. Running \
both at once leads to crashes that neither can explain. Remove the other loader, or at least its \
winhttp.dll, before you start with Patchbay. Mods for other loaders do not work in Patchbay.";

HOOK_MISSING = "PB6009", Error, "Patchbay is not installed in the game folder",
"version.dll is missing or outdated. Steam removes it when it repairs the game files. Install it \
again; a normal start from Steam stays unmodified.";

COMPONENTS_MISSING = "PB6010", Error, "Patchbay's own files are incomplete",
"The loader, the mod runtime or .NET is missing from Patchbay's folder. Start Patchbay again: \
Patchbay.exe has all of them inside and puts them back. If they go missing again, a virus scanner may \
have removed them; look at its history. patchbay.exe, the program for authors, takes them from the \
folder `components` next to `tools`, so unpack Patchbay-Dev.zip completely.";

BINDINGS_MISSING = "PB6011", Error, "The game has not been analysed yet",
"Mods use the game through a file that is generated on your computer for exactly this build. It is \
missing or belongs to another build. The launcher creates it automatically; authors run `patchbay \
bindings`.";

LAUNCH_FAILED = "PB6012", Error, "The game could not be started",
"Steam did not start the game. Check that Steam is running and logged in and shows no dialog that \
waits for an answer.";

INDEX_FAILED = "PB6013", Error, "The game could not be analysed",
"Patchbay starts the game for a moment to list its types and methods. It ended without a result. \
The log named in the message says why. Try again; after a game update, a newer Patchbay may be \
needed.";

HOME_FOLDER = "PB6014", Error, "The Patchbay folder cannot be used",
"Patchbay keeps mods and instances in one folder, normally %LOCALAPPDATA%\\Patchbay. The path must \
be complete, for example D:\\Mods\\Patchbay, and the folder writable.";

SETTINGS_FILE = "PB6015", Error, "settings.toml is damaged",
"The settings cannot be read. If you edited the file, undo the change; deleting it restores the \
defaults and does not touch your mods.";

STEAM_FILE = "PB6016", Error, "A file of Steam cannot be understood",
"Steam's list of libraries or its record of the game has an unexpected form. Restart Steam, which \
writes it again. If that does not help, report the problem with the file named in the message.";

// ---- PB61xx: updates of Patchbay itself ----

UPDATE_FAILED = "PB6101", Error, "Patchbay could not be updated",
"The new version could not be downloaded, put in the place of the old one, or started. Patchbay only \
gives up the old version when the window of the new one is open, so the old one is still there and \
works. Try again later. You can also download Patchbay.exe yourself, close Patchbay and replace the \
old file with it.";

UPDATE_DAMAGED = "PB6102", Error, "The downloaded Patchbay is not the one that was published",
"The size or the SHA-256 of the file differs from what GitHub says about the release, or the file is \
no program. The download was damaged or changed on the way. It was deleted and never started. Try \
again, if it persists from another network.";

UPDATE_FOLDER = "PB6103", Error, "Patchbay may not change files in its own folder",
"An update replaces Patchbay.exe, and Windows does not allow that in this folder. Common reasons: the \
folder belongs to an administrator, such as C:\\Program Files, or a security program protects it. Move \
Patchbay.exe into a folder of your own, for example C:\\Games\\Patchbay, or download the new version \
yourself. Your mods and settings are in another place and stay.";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_ascending_and_well_formed() {
        for pair in ALL.windows(2) {
            assert!(
                pair[0].id < pair[1].id,
                "{} is not before {}",
                pair[0].id,
                pair[1].id
            );
        }
        for code in ALL {
            assert!(
                code.id.len() == 6 && code.id.starts_with("PB"),
                "{}",
                code.id
            );
            assert!(
                ('1'..='6').contains(&code.id.chars().nth(2).unwrap()),
                "{}",
                code.id
            );
            assert!(
                !code.title.ends_with('.') && code.title.len() < 80,
                "{}",
                code.id
            );
            assert!(code.explanation.len() > 40, "{}", code.id);
        }
    }

    #[test]
    fn codes_are_found_as_people_type_them() {
        for text in ["PB2002", "pb2002", " 2002 "] {
            assert_eq!(find(text).unwrap().id, "PB2002");
        }
        assert!(find("PB9999").is_none());
        assert!(find("").is_none());
    }

    #[test]
    fn no_text_offers_a_way_out_of_the_sandbox() {
        for code in ALL.iter().filter(|code| code.id != "PB1011") {
            assert!(!code.explanation.contains("abilit"), "{}", code.id);
        }
    }
}
