# Patchbay architecture

Patchbay lets players install and combine mods for STAGE TOUR, and lets authors write them in C#
with errors reported before the game starts. This document is the contract between the parts. If
code and document disagree, one of them has a bug.

## Rules that shape everything

1. **Never touch game files.** We add `version.dll` and `patchbay.ini` next to the game and nothing
   else. A normal Steam launch is an unmodified game.
2. **Find problems early.** Whatever can be known at build time is reported at build time, else when
   packing, else when installing, else before launch. The game log is the last resort.
3. **A mod may touch the game and nothing else.** Every mod runs in a sandbox, and nobody can switch it
   off. The internet is open only through Patchbay, and only for the sites a mod lists. No text may promise
   more than the sandbox does, see "Sandbox".
4. **It is about fun, and it is fair.** Modded players keep playing online with their friends, in
   parties and by invitation. Their scores are saved on their own computer, Patchbay blocks the game's
   score upload, and the player is told so. No achievements while modded, no unlocks of paid
   content, no song or DLC extraction. Never hide from the game.
5. **Never redistribute the game.** Bindings are generated on the player's computer. The registry
   may publish an index of names and signatures, never code or assets.
6. **Mods survive small updates.** Everything is found by name and exact signature at run time.
   Never store addresses, offsets or indices in a mod.

## Parts

| Path | What it is |
|---|---|
| `crates/bootstrap` | `version.dll`: passes calls through, starts the loader when asked |
| `crates/loader` | `patchbay_loader.dll`: hosts .NET, hooks, verifies hashes, writes the game index |
| `crates/detour` | inline hooks, exception-safe native calls |
| `crates/plan` | launch plan shared by launcher and loader |
| `crates/gameapi` | the game index (`.pbapi`) and lookups |
| `crates/clr` | reads and writes .NET assemblies, reads IL and portable PDBs |
| `crates/bindgen` | index → `StageTour.dll`, the C# view of the game |
| `crates/core` | manifests, versions, resolver, packages, registry client, instances, Steam, diagnostics |
| `crates/check` | checks a mod against the index and the safety rules, and all mods before a start |
| `crates/cli` | `patchbay.exe`, for authors and registry maintainers |
| `crates/launcher` | `Patchbay.exe` for players: browse, install, instances, launch |
| `managed/Patchbay` | `Patchbay.dll`: mod API and interop |
| `managed/Patchbay.Runtime` | loads mods, dispatches events and patches |
| `managed/Patchbay.Game` | game-specific API built on the bindings: songs, gameplay events, UI |
| `managed/StageTour.txt` | what it uses of the bindings, to compile it on computers without the game |
| `scripts/package.ps1` | builds all of it in release mode into `dist\Patchbay` or `-Target` |
| `scripts/release.ps1` | makes the two files of a release from that: `Patchbay.exe` and `Patchbay-Dev.zip`, the rest |

```
Patchbay.exe            crates/launcher, with components\ inside of it. Cargo calls it patchbay-launcher.exe, because
                        Windows cannot keep Patchbay.exe and patchbay.exe apart in one folder
components\             loader, version.dll, runtime, mod API, dotnet\, sdk\ (for the projects of mods),
                        THIRD-PARTY.txt (all licences), contents.json (which files these are)
tools\patchbay.exe      crates/cli
mods\                   the packed examples
README.txt              for authors: where to start
```

**Patchbay's own files** go to `<home>\components\<version>\`. Players get one file, so the launcher contains them as
one archive: `scripts/package.ps1` makes it with `components::pack`, and `crates/launcher/build.rs` puts the file named
in `PATCHBAY_COMPONENTS` into the program. Without this variable the launcher contains nothing and copies
`components\` from the folder it is in, as `tools\patchbay.exe` always does. The archive is compressed with LZMS, which
Windows has itself, as one piece: 25 MB, where a zip file has 35. `crates/core/src/components/archive.rs` describes it.

- `components::unpack` (archive) and `components::bring` (folder, next to the program or one above it) work in a new
  folder and move it into place at the end, so an interruption leaves the old files or none.
- `contents.json` has the id of the archive and the size and time of every file. A look compares only these. If one is
  missing or differs, all are brought again.
- Both programs of a release have the same id, so they use the same files and neither replaces those of the other. That
  is why the files for the projects of mods are in the archive too, though players do not need them.
- Files with another id but the same version replace the old ones. Then the bindings of this version are deleted,
  because the other build may generate them differently.
- While the game runs, nothing is replaced.
- If files are missing right after they were written, a virus scanner was faster, and Patchbay says so (`PB6010`). It
  says the same if `tools\patchbay.exe` was started inside the zip file, without `components\` next to it.

`Patchbay.Game.dll` is compiled against the bindings, so the first bindings are made without it:
`patchbay bindings` is content with the loader and `version.dll` next to `patchbay.exe`, where cargo puts
all three. Everything else needs all components.

No binary needs the Visual C++ runtime. Nothing of the game is in the package: the script compiles
`Patchbay.Game.dll` against `managed/StageTour.txt`, which has names only, and refuses to pack bindings. It also
refuses programs and DLLs with the path of the author's user folder, which contains the account name. The
packed debug information of the .NET DLLs is unpacked for that. All of this is checked before the files go into the
archive, and the DLLs of the examples before they are packed. The programs are not signed yet.

## Start of a modded game

1. The launcher resolves, checks and writes `<home>\launch\<instance>.ini` and `.json` (the plan),
   then runs `steam.exe -applaunch 4452700 --patchbay=<instance>`.
2. `version.dll` sees the argument and wraps `il2cpp_init`. After the real function returned it
   loads the loader named in the `.ini`. The command line carries a name, never a path.
3. The loader verifies the SHA-256 of every code file, starts .NET with only the framework files in
   the plan, and calls `Patchbay.Runtime.Entry.Start`.
4. The runtime installs its own hooks but runs no mod yet: **the engine does not exist until the
   first frame** and calling it earlier crashes. On the first call of
   `UnityEngine.UnitySynchronizationContext.ExecuteTasks` it loads the mods in plan order.

"Play" starts Patchbay also if no mod is on, because a party may bring some. "Play without mods" starts the unchanged game and writes nothing.

Steam starts the game from the folder it knows. The settings can name another one for the case that
Steam's record is not understood, but if the record names a different folder, nothing is started.

The launcher follows the start through files: the runtime writes how far it is to
`<home>\launch\<instance>.session.json`. What stops `version.dll` before that is in
`<home>\logs\bootstrap.log`, and what stops the loader in `<home>\logs\<instance>.log`. If one of them
gives a reason, or the game runs for 30 seconds and there is no session file, the game runs without mods.
The launcher says that and the reason, and does not suspect the mods. The same goes for a session file with
the state `failed`: then the runtime gives the reason, for example that fair play could not be installed.
The files stay until the next start with this instance, so the launcher still shows the reason after the
game has closed, also if it was closed itself in between. Steam does not tell when it will not
start the game (a login, a question, an update), so the player can stop waiting for it at any time.

The session file also has the process of the game. With it, a Patchbay that was closed and opened again finds the
instance the game runs with (`Session::running`), and `Instances` refuses to rename or delete that one. "Stop" sends
the window of the game the same message as its cross, and ends the process if it is still there after 8 seconds
(`steam::stop`). What the player stopped is not shown as a crash.

`<home>` is `home=` in `<game>\patchbay.ini`, else `%LOCALAPPDATA%\Patchbay`:

```
launch\<instance>.ini|.json     games\<build id>\index.pbapi, <version>\StageTour.dll
instances\<name>\instance.toml, patchbay.lock, data\<mod id>\...
cache\<sha256>\                 unpacked package, read-only, shared by instances
components\<version>\           loader, runtime, .NET          logs\   settings.toml
```

`<version>` is that of Patchbay. The bindings depend on it too, because another version may generate them
differently; the index stays, so an update of Patchbay does not start the game to look at it again.
After an update of Patchbay or of the game, the launcher deletes the folders of other versions once
(`components::forget_others`), and it replaces an old `version.dll` in the game folder without a question
(`install::refresh`). It never puts one where none is: a player may have removed it.

The cache is shared: an instance only names the hashes it uses. When a change brings other files of a mod, the
versions of it that no instance uses any more are deleted (`Instances::clean_replaced`). A mod that was only
removed stays, so that adding it again needs no download.

**Updates of mods** (`Backend::update_mods`): after every refresh of the list, after every change and after the end of
the game, the launcher plans `Update` for every mod of every instance. It holds back mods whose new version has
other `hosts`, never touches local mods, and respects the versions the player accepts. If the check of the start finds
something new against the result, the instance is restored. Nothing is changed while the game runs. This runs without
blocking the window; what the player does with mods meanwhile is done afterwards.

`patchbay://` links open the launcher that was started last. It writes that into the registry of the user as long as
Patchbay is in the game, and "Remove Patchbay from the game" takes it out again. A link only opens a question.

The address of the registry and its key are part of the program. For another registry, `patchbay registry use` writes
`registry` and `registry_keys` into `settings.toml`; the launcher follows them, but has no field for them.

Every session gets the bindings and `Patchbay.Game.dll`, even if no mod has code: the Mods menu in the game
needs them.

## Updates of Patchbay

`crates/core/src/update.rs` asks GitHub for the newest release and takes it if its tag is a newer version and
its `Patchbay.exe` has a size and a SHA-256. Only hosts of GitHub are asked, also after a redirect. Windows lets
nobody write to a program that runs, but it can be renamed. So the new one is written next to it as
`Patchbay.exe.update` and checked, the old one becomes `Patchbay.exe.before-update`, the new one takes the name and
is started, without the arguments of the old one. The old one waits until the new one has written the line
`patchbay is ready` to its output, which it does when its window is open, and only then closes. **Every later
version has to write this line**: if it does not come within 90 seconds, or the new program ends, the old one ends
the new one, takes its name back and says why. The new one deletes the old file at its start, and also what an
interrupted attempt has left. While `Patchbay.exe.update` is open for writing, no other window can update. If another
window has already replaced the program, the new one is only started. `updates.rs` in the launcher decides when to
look (at the start, then every 4 hours) and when to ask: not in front of another dialog, during a job, while somebody
types or while the game runs. Only a program built with `PATCHBAY_REGISTRY`, as releases are, looks at all.

## Manifest: `patchbay.toml`

```toml
[mod]
id = "yourname.fancy_highway"      # author.name, [a-z][a-z0-9_]{1,31} on both sides
name = "Fancy Highway"             # 1..64 characters
version = "1.2.0"                  # strict SemVer
description = "One line for the store."   # 1..200
authors = ["Your Name"]
license = "MIT"                    # optional SPDX expression
website = "https://..."            # optional, https only
tags = ["visual"]                  # from a fixed list
side = "client"                    # or "lobby": everybody in the party needs it, see "Playing together"
icon = "icon.png"                  # 256x256 PNG, at most 512 KiB
readme = "README.md"

[code]                             # absent for content-only mods
main = "FancyHighway.dll"
libraries = []                     # further managed DLLs in the package

[internet]                         # absent for mods that do not use it
hosts = ["api.twitch.tv"]          # 1..10 exact names, no addresses, ports, wildcards or local names

[dependencies]                     # installed automatically
"someone.noteskins" = ">=1.0, <2"
[optional]                         # used if present
"someone.stats" = ">=0.3"
[conflicts]
"other.highway" = { version = "*", reason = "both replace the highway" }

[game]
patchbay = ">=0.1, <0.2"           # mod API
builds = []                        # build ids the author tested; information only
```

Unknown keys are errors with a suggestion. Version requirements need explicit operators
(`>=`, `<`, `=`, `^`, `~`), comma means "and"; a bare version is refused with a hint.

Players see `hosts` before they install a mod, and what an update adds to it (`PB1018` for a name that is not
possible). The list goes into `manifest.json`, the registry and the plan (`hosts` of every mod), where the
runtime gets it from.

`abilities` in `[code]` and in the lists of a registry is left from an earlier design, in which mods could ask
for more. It may be there if it is empty. Anything in it is an error (`PB1011`).

**Package** `.patchbay`: a zip with `patchbay.toml`, `manifest.json` (canonical form of the
manifest plus the SHA-256 of every file), icon, readme, DLLs and content. Only relative paths with
`/`, no `..`, no links, no duplicates ignoring case, no reserved Windows names, no executables or
scripts, at most 512 MiB unpacked. DLLs must be managed and listed in the manifest.

## Registry

Static files, so any web host works. Everything is addressed by hash.

```
/v1/registry.json          { "format":1, "name", "api_url"?, "generated" }
/v1/mods.json              list for browsing: id, name, description, authors, tags, side, latest, icon, trust, downloads?, updated
/v1/mods/<id>.json         all versions: manifest, sha256, size, url, published, yanked?, trust, games
/v1/files/<sha256>.patchbay    /v1/icons/<sha256>.png    /v1/readmes/<sha256>.md
/v1/games.json             build id → steam build, version text, index sha256, status per mod version
/v1/games/<build id>.pbapi
/v1/advisories.json        revoked versions with reason and severity
/v1/root.json, *.sig       Ed25519 signatures over mods.json, games.json, advisories.json and a hash
                           list of every mods/<id>.json; expiry date; the public key is pinned in the launcher
```

Trust labels: `reviewed` (a person read this version), `checked` (automatic checks only), `local`
(not from the registry). Published versions never change; they can be yanked (not chosen for new
installs) or revoked (blocked at launch). A revoked version that is in use stays if there is no other, so
that the rest of the instance can still be changed; every plan names it (`PB5004`, a warning there).

### Uploads

People who do not want to write a pull request by hand upload the file on the website, which then makes the pull
request. Before that, `patchbay registry inspect` answers for one file, with the checks a pull request gets:

| Verdict | When | What the website does |
|---|---|---|
| `passed` | it follows the rules | the author can publish it |
| `needs_fix` | it breaks a rule | says what to change |
| `malicious` | it breaks a rule *and* has something no honest mod has | refuses it and counts it against the account |

Nothing that needs a fix gets published either, so `malicious` decides nothing about safety, only about blame.
That is why it takes proof: a path that leads out of the package, a program under the name of a picture or a
text, a file that an advisory calls critical, or code that leaves the sandbox and also names the password
store of a browser, a wallet, the switches of Windows' protection and the like (`crates/check/src/intent.rs`).
Starting a program or bringing a native DLL is only `needs_fix`: people try that without meaning harm.

`attention` in the answer lists what is allowed but worth a look, such as the name of somebody else.

## Checking

Diagnostics look like rustc's and carry a stable code explained by `patchbay explain PB....`:

```
error[PB2002]: `MenuManager` has no method `Updaet`
  --> src/MyMod.cs:14:5
   |
14 |     [Before(typeof(MenuManager), "Updaet")]
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   = help: did you mean `Update`?
```

`--format human|json|msbuild`. Ranges: `PB1xxx` manifest and package, `PB2xxx` use of the game's API,
`PB3xxx` patches, `PB4xxx` the sandbox and safety, `PB5xxx` dependencies and instance, `PB6xxx`
installation and environment. Severity `error`, `warning`, `note`.

Checked: every type, method, field, enum value and constant a mod uses from `StageTour.dll` exists
in the index with the same signature (enum values and constants are inlined by the C# compiler and
recorded by the build step); patch targets exist, are unambiguous, have code of their own
(`sharers == 1`) and fit the patch method; nothing leads out of the sandbox; framework assemblies; package rules;
two mods that both `[Replace]` one method. A type of the mod as type argument in a call to the game is an
error, because `GameClass.Find` throws there (`PB2011`). That includes `Is`, `Box` and `Unbox` of
`Il2CppObject`; `As` and `Cast` with a class of the mod are only a warning, because they work for objects
the mod made itself. Warnings: a class of the mod that derives from one of the game, which the game treats
as its base class (`PB2012`), and a patch that writes to a parameter without `ref`, or into one that is an
`Il2CppStruct` (`PB3018`). A `[Replace]` without `original` may do that, because nobody else gets the values.

**Before a start** all enabled mods go through the same check together, against the installed build and
the files of Patchbay that will be loaded (`check_plan` in `crates/check`). An error stops the start.
Players get one message per mod: it does not fit this version of the game (`PB5005`), reaches out of the
sandbox (`PB4001` to `PB4006`), uses what is out of reach (`PB4017`) or is on the wrong side (`PB4021`). The first technical
messages follow as notes; warnings are for authors and are left out. Conflicts are shown as they are.
The launcher does this at every look at an instance, so a new mod that does not fit is named right after
it was added, and again when Play is clicked. A refused start names only the errors; the warnings stay
next to the instance.

Nobody has to ask for an analysis. If only the bindings are missing, because another build of Patchbay came
(`crates/core/src/components.rs` deletes them), a look at an instance makes them again from the index (`Prepare::renew`),
without the game. Only a missing index needs the game, so only after an update of it. Then Play starts the game
in index mode first, and the check comes after it.

If a local mod is refused, the look also reads its source again (`Backend::use_newer_files`). Another file that
passes the same check replaces the old one without a question, unless it names new sites or changes other mods:
then the player is asked. Nothing is replaced while the game runs.

Index and bindings are read once per build, and a result is kept for as long as the same packages meet the
same files.

**Controllers in the launcher.** `pads.rs` reads XInput in a thread of its own, and sends presses only while the
window is in front, because the same controller plays the game. `focus.rs` moves the focus instead of egui, which
cannot go into a row with buttons, to something scrolled out of view or into a menu. Every screen, page and dialog
says with `focus::start` where to begin, and remembers where the player was. `control.rs` maps the buttons and
draws the line that explains them, `keyboard.rs` has the letters on the screen. A new widget must call
`focus_ring` or `focus::follow`, a list `focus::scroll`, and a text field `widgets::field`. Tests press buttons with
`App::pads`.

## Sandbox

A mod can change the game. It cannot open files other than its own, start programs, open web pages, read the
clipboard, listen to the microphone or run native code. It can only use the internet through Patchbay, for the
sites it lists, see "The internet". This holds for every mod, from the registry or from a file, and there is no
exception to ask for. (`Backend::without_sandbox` in
`crates/launcher` is for the program that runs Patchbay's own game tests. Nothing that players get sets it.)

**How it works.** .NET has no walls inside a process, so the wall is a check before the code runs.
`crates/check` reads every instruction of every DLL of a mod and refuses the whole mod if one of them leads
out. This happens when it is packed, in the registry, when it is installed from a file (or, if the game was not
analysed yet, only later) and before every start. The loader and the runtime then load exactly these files,
because the plan has their hashes. The rules are lists of what is open. What is on none of them is closed.

| What | Rule | In `crates/check` |
|---|---|---|
| .NET | Only listed types and members are open. No files, network, processes, reflection by name, `Marshal`, `Unsafe`, serialisers that create types by name. JSON only for data, because the serialiser would read every property of an object of the game | `framework.rs`, `json.rs` |
| The code itself | No pointers, P/Invoke or native code. IL is followed step by step, because IL that lies about its types could read any memory without a pointer | `sandbox.rs`, `flow.rs` |
| The game and Unity | Only listed namespaces are open, and in them nothing that takes or gives a path, an address of a page, a command or raw memory, creates or calls something by name, or belongs to a closed part. The names of functions, parameters and fields decide, so something new in the game is closed until somebody has looked at it | `closed.rs` |
| The player's account | Logins, ids of accounts, friend codes, keys of parties and the game's online service are closed, also to patches that only watch, because a mod could send them to its sites | `policy.rs`, `limits.rs` |
| Patches | A patch that can change what goes into such a function, or comes out of it, is refused, and so is a `[Replace]` of it. Watching is fine, unless it shows a path, a secret or what the microphone hears | `sandbox.rs`, `policy.rs` |
| Patchbay | Only the mod API and the harmless types of `Patchbay.Interop`. The runtime and everything internal are closed | `sandbox.rs`, `limits.rs` |
| Own files | Paths cannot leave the two folders of the mod, see "Own files". At most 256 MB and 10000 files, and none that Windows runs. The settings have 1 MB, and the log 8 MB per mod and start | `FolderPath.cs`, `SettingsFile.cs`, `Log.cs` |

More walls stand behind it. The plan lists the files of .NET, and those for processes are not there in a game
with mods. Those for the network and the Windows registry are, because Patchbay itself needs them, but
`ModContext` does not hand them out to a mod. And the bindings leave out the network, crypto and shop
libraries of the game.

**What it does not promise.**

- It is made by Patchbay, not by Windows. The game still runs with the player's rights, so a hole in the
  checker, in .NET or in the game's code is a hole in the sandbox. So far only Patchbay's own tests have tried
  to get out. Nobody else has looked for holes yet.
- It knows the functions of the game by their names. A function that does something outside of the game with a
  value that looks harmless would not be noticed.
- A mod that lists a site can send there whatever it can see: what happens in the game, the names of friends,
  and texts on the screen, also those the player types into the game.
- A mod can press every button in the game, also those of the Mods page and "Install" when a party has mods. So
  it could change the settings of another mod. What leads out of the game is asked outside of the game.
- A mod can still crash the game, slow it down, and change or delete the game's own settings and scores with the
  game's own functions.
- The runtime trusts the plan of the launcher. Who can write to `<home>` is outside of the sandbox already.

## Mod API

```csharp
using Patchbay;

public sealed class FancyHighway : Mod            // exactly one per main assembly, public, no-argument constructor
{
    protected override void OnLoad() {            // first frame; engine and hooks usable
        Log.Info("hello");
        Settings.Bind("speed", 1.5f, "Scroll speed", min: 0.5f, max: 3f);
        Events.Update += dt => { };               // removed automatically when the mod is disabled
        string words = ReadContentText("words.txt");      // from the folder content of the package
        WriteDataText("diary.txt", words);                // kept when the mod is updated
    }
    protected override void OnUnload() { }        // game quits
}

static class Patches {
    [Before(typeof(LoadingScreen), nameof(LoadingScreen.UpdateStatusText))]
    static Flow BeforeStatus(LoadingScreen self, ref string localizationKey) => Flow.Continue;  // Flow or void

    [After(typeof(GameplayManager), nameof(GameplayManager.FinishSong))]
    static void AfterFinish(GameplayManager self) { }

    [Replace(typeof(X), nameof(X.M), typeof(int))]     // parameter types pick an overload
    static int Instead(Original<int> original, X self, int a) => original.Invoke() + 1;
}
```

Patch methods are static. Parameters are matched by name with the target's; `self` is the object,
`result` the return value (`After`), `original` runs the next replacement or the game's method
(`Replace`). `ref` lets a patch change a value. `Flow.Skip` skips the original; the target must
then return void or the patch must take `ref result`. Order: `Priority`, then load order. An
exception in a patch is logged with the mod's name and the game continues; after 10 failures the
patch is disabled.

Game code may only be called on the main thread or inside a patch; the interop layer checks this
and throws a clear exception instead of crashing. `MainThread.Run(...)` and
`await MainThread.NextFrame()` get back to it.

**Own files** are the only ones a mod can reach. `ReadContentText` and `ReadContentBytes` read what the author has put into
`content`. `ReadDataText`, `ReadDataBytes`, `WriteDataText` and `WriteDataBytes` are for the data folder of
the mod; reading gives null if there is no such file. They refuse every path that could mean something
else: a drive or a slash in front, `..`, `:`, device names, names Windows would change, and links in the
folder. A new file replaces the old one as a whole, so if the game crashes, no half of one is left under
its name. Whatever keeps Windows from writing it is an `IOException`, and so is a data folder that would
have more than 256 MB or 10000 files and folders. `settings.toml` can be read but not written, because it
belongs to Patchbay. Nothing tells a mod where its folders are, also no exception, because the path has the
name of the player's Windows account in it.

**Settings** belong to the player. Those of a lobby mod decide what is played, so in a party the
host's values count for everybody, see "Playing together":

- `Value` is always the value that counts, so a mod needs no code for parties. Setting `Value` changes
  the player's own value, and only that is written to the file. For a guest it does nothing while the
  host's value counts, so he has his own values back after the party.
- `Own` is the player's own value. For the host it is ahead of `Value` until the others know it, so
  keys that change a setting step by step start from it: `speed.Value = speed.Own + 0.25f`.
- `Changed` is raised when the value that counts changes, whoever changed it. A lobby mod that is
  switched off is not told; if something is different when it is on again, it is told once, before
  `OnActivated`. A handler may set other settings, for example for a preset. If a party is the reason
  for the change and not the player, that does nothing: the host sends all his values himself.
- A lobby mod binds all its shared settings in `OnLoad`, always with the same names, types, defaults and
  limits. What depends on the computer or the player is `personal`. Else friends with the same mod seem
  to have another build of it, and it stays off.
- What a mod changes all the time, such as a counter, should be `personal` too. It does no harm, but each
  new value needs another agreement.
- `Settings.Bind("colour", 1, personal: true)` keeps a setting out of this, for looks and sounds.
  Text settings are always personal, because they may hold names or folders.
- Give every number of a lobby mod its limits (`min`, `max`). They are the only protection from a host
  whose value makes no sense for the mod.

**The internet** (`Mod.Internet`, `InternetGate.cs`). Mods have no other way there: the checker refuses the
network parts of .NET and of the game, and `ModContext` does not hand out their files. One `HttpClient` handler
of Patchbay serves all mods, without cookies, logins or a proxy. The gate lets through:

- `https` and `wss` on their usual port, to a host from the mod's list. A redirect goes through the gate again,
  and `Authorization` is not sent on to another host.
- Only addresses that belong to the internet. This is decided for the numbers a name leads to, right when the
  connection is made, so a name cannot lead to the player's router or to this computer.
- 32 MB per answer, counted after unpacking, 4 MB per request, eight requests at once, 300 per minute, four open
  connections, and a minute without anything new. Mods cannot set headers such as `Host` or `Cookie`.

When a mod is switched off, everything it has open ends and nothing new starts. The gate does not look at what
a mod sends. So the checker keeps the account of the player, login tickets and the codes of parties away from
mods. What a mod could still tell its own site is what happens in the game, and what the player types into it.

## Interop contract (bindgen ↔ `Patchbay.dll`)

`StageTour.dll` holds one public type per game type in one assembly. Generated bodies contain no
logic, only calls into namespace `Patchbay.Interop`. Positions (`assembly`, type, method, field)
refer to the index of exactly this build; the assembly carries
`[assembly: GameBuild("<game assembly sha256>", "<metadata sha256>")]` and the runtime refuses any
other build. Mods never contain positions, they reference members by name through normal metadata.

```csharp
[GameType(int assembly, int index)]          // on every generated type
[OriginalName("...")]                        // on members whose C# name differs from metadata

readonly struct ObjectPointer                // wraps nint so it cannot collide with game constructors
class Il2CppObject                           // = System.Object; ctor(ObjectPointer); Pointer; As<T>(), Cast<T>(), Is<T>()
class Il2CppStruct : Il2CppObject            // boxed copy of a struct that contains references
class Il2CppDelegate : Il2CppObject          // static T Create<T>(System.Delegate)
class Il2CppArray<T> : Il2CppObject          // indexer, Length, IEnumerable<T>, implicit from T[]

ref struct GameCall {
    void Begin<TDeclaring>(int method, Il2CppObject? self);
    void Self<TSelf>(ref RefSlot<TSelf> self);            // after Begin(.., null): instance method on a real C# struct
    void TypeArg<T>();                                    // generic methods, before the arguments
    void Arg<T>(ref T value);                             // address of the C# argument
    void Ref<T>(ref RefSlot<T> slot);                     // ref, in and out parameters
    void Invoke();                                        // throws Il2CppException
    T Result<T>();
}
struct RefSlot<T> { void Load(ref T from); void Store(ref T to); }
static class GameObjects { ObjectPointer New<T>(); }       // allocate, before calling a game constructor
static class GameField {
    T Get<TDeclaring, T>(Il2CppObject self, int field);  void Set<TDeclaring, T>(Il2CppObject self, int field, T value);
    T GetStatic<TDeclaring, T>(int field);               void SetStatic<TDeclaring, T>(int field, T value);
}
```

Body of `int M(string a, ref Foo b)`: `Begin<X>(7, this)`, `Arg<string>(ref a)`,
`slot.Load(ref b)`, `Ref<Foo>(ref slot)`, `Invoke()`, `slot.Store(ref b)`, `return Result<int>()`.

**Type mapping**

| Game | C# |
|---|---|
| primitives, `string`, `IntPtr` | the same; `string` is copied |
| `object`, `System.Enum`, `T[,]`, `TypedReference` | `Il2CppObject` |
| `T[]` | `Il2CppArray<T>` |
| pointers, function pointers | `nint` |
| enum | enum with the same underlying type and values |
| struct with only primitives, enums and such structs, not generic | struct with explicit layout and real fields |
| `Nullable<T>` of the above | `T?` |
| any other struct, generic structs | class deriving from `Il2CppStruct` |
| class; interface | class; class deriving from `Il2CppObject` (interfaces are reached with `As<T>()`) |
| delegate | class deriving from `Il2CppDelegate` with implicit conversion from `Action<...>`/`Func<...>` |
| namespaces `System`, `System.*`, `Microsoft.*` and `Mono.*` | prefixed: `Il2CppSystem...` |

All members are public. Names that C# cannot spell are sanitised (`<`, `>`, `.`, `|`, `` ` `` → `_`) and marked
with `[OriginalName]`; `<X>k__BackingField` is left out when property `X` exists; clashes get `_2`,
`_3`. A field named like a method or property gets the suffix. Members whose signature cannot be
expressed are left out, and `bindgen` reports how many and why.

Bindings leave out assemblies mods have no business with (Steamworks, Epic, Sentry, networking and
crypto libraries, the native song decryption). Types from those assemblies appear as `Il2CppObject`.

**Marshalling.** Calls go through `MethodInfo.invoker_method(methodPointer, method, self, void** args, void* ret)`
with the native `call` thunk, so calling conventions, struct returns and fully shared generics are
the game's own business. Virtual methods are resolved on the object first. Objects held from C# have
a GC handle (pointer sized), freed by the finaliser. References are written with
`il2cpp_gc_wbarrier_set_field` because the incremental collector is on. Never use
`il2cpp_class_get_method_from_name`: it returns the first overload and searches base classes.

**Hooks.** One native hook per method, one ordered chain of patches behind it. `CallFrame` holds the
registers: slot n is in `Float[n]` for `float`/`double`, else in `Int[n]`, from the fifth on in
`Stack`. Structs of 1, 2, 4 or 8 bytes are in the slot itself, others by address. A returned struct
of another size uses a hidden pointer in slot 0 and moves everything by one. The last argument is
the `MethodInfo*`.

## Fair play

What a modded player gets: **friends' parties and invitations work, scores are saved locally and
shown as usual, and Patchbay blocks the game's score upload.** The game is not put into offline mode.

`Patchbay.Runtime` enforces this itself, before any mod is loaded, with hooks found by name and
signature. **If a gate marked "required" cannot be installed, no mod is loaded** and the player is
told why, in the launcher and with `Game.UI.Message` in the game. For the message the bindings must fit this
build and `Game.UI` must find what it needs; no mod runs for it, and no song is touched. Mods cannot switch
fair play off through the API, and the session stays marked until the game closes. It is a promise to other players, not a security boundary: a hostile mod could undo it, so the
checker refuses mods that reference these members.

| Gate | What it does | |
|---|---|---|
| `RebirthApiManager.StartStream` | returns a zeroed 40-byte result, which the game treats as a failed connection: no inputs, score or replay are submitted. `rcx` is the return buffer, `rdx` is `this` | required |
| `CheckboxAchievement.MarkCompletion`, `CountedAchievement.set_Progression`, `SongTrackingAchievement.AddSong` | skipped. Never block the Steam calls instead: the game would store the achievement as done and never send it again | required |
| matchmaking with strangers (`SocialManager.StartMatchmaking`, `QuickJoinRoom`) | refused, because strangers did not agree to play with a modded game. The game shows its own "search failed" page. Creating a party, invitations, joining friends and rejoining are untouched | optional |
| after `GameplayManager.SpawnPlayers` | clears the list of inputs per uploading player. Without an upload the game fails to look up a friend whose connection comes back, and never shows them again | optional |
| `GameplayAnalyticsReporter.TrySubmit` | skipped, so modded runs do not distort the developer's statistics | optional |
| after `SentryOptionConfiguration.Configure` | sets `Enabled = false`, so crashes caused by mods are not reported to RedOctane as crashes of the game | optional |

The game asks for an upload in every song, also if only its own bot plays, so a call of `StartStream`
does not mean that something was sent. No other patch can undo the skip of a gate: whatever mods do
before or after it, the game's method does not run.

`Band.DisableSaves` is never called: it would stop the local scores and would not stop the upload. The
game itself calls it when a friend leaves in the middle of a song, so that song is not saved, with or
without mods.

What this cannot promise: the game sends running and final scores to the other members of a party
through RedOctane's server, which friends need to see each other play. What the server does with them
cannot be seen from the client. So the wording for players is "Patchbay blocks the game's score
upload". If a modded player hosts, nobody sends the closing data of the song for the others; whether
friends without mods then still get their official score has to be tested.

Friends in a party see the score a modded player's game reports. Mods that change scoring or charts are
therefore lobby mods, see the next section.

## Playing together

Every mod is on one of two sides, `side` in the manifest:

- **`client`** (default): only this player sees or needs it: looks, sounds, menus, tools. It works in
  every party, whoever else is there.
- **`lobby`**: it changes what is played: charts, notes, scoring, health, modifiers, song speed.
  Everybody in the party needs the same build of the same mod, and plays with the host's settings.

**Alone, both sides simply work.** In a party, a lobby mod is active only while every member has it.
Otherwise the runtime switches it off for this party and tells the player why, for example "Double
Notes is off: Alex does not have it, Sam has 1.1.0 instead of 1.2.0, Kim has a different build of it". A mod is never the reason that
somebody cannot join, and friends without Patchbay are members like any other: they have no lobby
mods, so lobby mods are off while they are there.

- *Switched off* means: the runtime skips the mod's patches, its events do not fire and
  `Mod.IsActive` is false. It stays loaded. `OnActivated` and `OnDeactivated` tell the mod, so it can
  undo what it changed. Its coroutines wait, and so does what follows an `await` on the main thread;
  nothing is lost. A client mod is always active.
- A song may start right after `OnDeactivated`, so a mod undoes everything in it at once. What comes after
  an `await` there runs when the mod is on again, after `OnActivated`.
- Code that .NET or the game calls directly, such as the handler of a `Progress<T>` or of a button, still
  runs in a mod that is switched off. It has to check `IsActive`.
- The state and the settings change only between songs. They are fixed when the song starts loading.
  Somebody who joins during a song is compared for the next one.
- Compared are mod id, exact version and build, of the lobby mod and of everything it requires. The
  build is a hash over the mod's DLLs, the files in `content` and the shape of its shared settings: names,
  types, defaults, limits, choices. The hashes of the files come from `manifest.json`, with which the launcher
  has just compared all of them, so the game reads none of them again, however large they are. The order of
  the files and upper and lower case (A to Z) in their names do not count. The launcher works out what belongs together and writes it into the plan (`party`
  of each mod); the runtime only compares.
  A library stays active for client mods even if a lobby mod that uses it is switched off. A client
  mod that requires a lobby mod is switched off together with it.
- The runtime compares; mods cannot answer for themselves. A list from another player is untrusted
  input: limited in size, parsed strictly, shown as plain text, and never a reason to download or
  start anything by itself.
- **The host's settings count.** Only values that differ from the default are sent. They are untrusted
  as well: one that is unknown, not exactly within the limits, not a number or not one of the choices
  makes the whole suggestion unusable. If they do not fit into the texts, the mod stays off and the
  host is told, also while he is still alone in his party, because a friend may come into his song.
  The Mods menu shows a guest "from the host" next to such a setting; neither he nor the mod can
  change it. The host may, and his change counts for everybody about a quarter of a minute later.
- Lists, settings and answers travel as Steam rich presence, in thirteen texts of our own (`patchbay`,
  `patchbay0`–`3`, `patchbayn0`–`3`, `patchbays0`–`3`) next to the game's. Friends without Patchbay notice nothing, and nothing is sent to the game's server.
  The game's own room messages would reach everybody, but how that server reacts to unknown ones
  cannot be known from the client, so they are not used.
- This works between Steam friends. **The host compares**, so every member has to be a Steam friend of
  the host, not of each other. If a host cannot read somebody, nothing new can be agreed on, not even
  switching off, and he sees "waiting" next to what he has changed.
- The texts contain mod ids, versions and short hashes that only mean something to members of the same
  party. No account number, Steam id, name or party key. The game's `connect` text holds the party key
  and is never read. Logs do not name friends either.
- `PartyCheck` does the talking, `PartyMods` applies the result, `PartySimulation` in the tests plays
  thousands of parties with slow texts and wrong clocks.
- **Install or leave:** a guest compares the host's list with his own mods. What is missing goes to the
  launcher's helper, which looks into the guest's own registry and answers for each mod: installed but
  off, in the store, only a file at the host, or not usable here. The game asks before anything is
  installed. The list of the host is untrusted: only the registry says what a mod is, and packages get the
  usual checks and hashes.
- **Join codes:** the game joins a party with a long secret, `<key>:<room>`. `JoinCodes` keeps it in an
  invisible Steam lobby that nobody enters. The code (eight characters, 40 bits) goes through PBKDF2;
  one part of the result is the name the lobby is searched by, the rest the AES-GCM key of the secret. So Steam and
  others who find the lobby learn neither the code nor the secret. The lobby is made when the player
  asks for the code and left when the party ends. Without Steam the long secret itself is the code.
  Neither is ever written into a log. The party stays one of the game, for friends only.

Steam needs seconds to bring a text, and not the same time to everybody. So nobody switches when a
text arrives. An agreement is a number, a moment on Steam's server clock, the members, the mods and the
host's settings:

1. The host suggests what all have in common, still without a moment. The guests confirm it.
2. The host has seen how long the answers took. He names a moment twice as far ahead as a text and its
   answer may need, which is 10 to 30 seconds. The guests confirm that too.
3. If the host has heard everybody when half of this time is over, everybody switches when the clock gets
   there. If not, the host withdraws the suggestion while there is time for that to arrive, and asks
   again. What counted before goes on counting.

If the host changes a value meanwhile, he sends the newest ones together with the moment, and later ones
with the next agreement. So a mod that changes a setting all the time blocks nothing.

- Somebody leaves: the agreement stays good. Somebody comes: it ends for everybody at once, because the
  game itself tells everybody. Whoever leaves and comes back is a new member. A new host asks again with
  his own settings; until then the old ones count, also if he is not a friend of everybody. A guest who
  cannot read him goes by the member who made the agreement, who is a friend of all that are in it.
- A song is played with what counted when the party began to play. A guest's game may load it a little
  later, and nothing that happens until then changes his mods.
- Every member publishes what counts for him. Whoever enters a running song takes exactly what those in
  it play with, or, if he does not have these mods, plays without and is told. If their texts have not
  arrived yet, he plays without as well.
- What remains: the clocks of two computers may differ by up to a second. If a song starts while they
  reach the moment, or if the host changes or crashes just then and a song starts within the next
  seconds, two players may play one song differently. The same happens with somebody who enters a running
  song before the texts about it are there, with a game that stands still while a friend comes and the song
  starts, or if Steam holds back a text for longer than the host has allowed for, which is at least 5
  seconds. The next song is fine again.

The checker compares the declared side with what the mod does. A `client` mod that patches or writes
to the engine, charts, scoring, health or modifiers is an error, because it would change the game for
friends who were not told. A patch that only looks is fine: `Before` or `After` without a result and without
`ref`. `in` only looks too, except at an `Il2CppStruct`, which the runtime stores back into the game. An
unnecessary `lobby` is a warning. The mod page, the list of installed mods and
the question before installing show the side as "Only you need it" and "Everyone in the party needs it". The
store has little room and shows a symbol, with the words when the mouse rests on it.

## `Patchbay.Game`

Written by hand on top of the bindings, so that mods survive updates that rename game internals.

```csharp
Game.Ready                      // once, when the main menu can be used for the first time; also for handlers that come later
Game.Songs.Started / Paused / Resumed / Left      Action<Song>
Game.Songs.Finished                               Action<SongResult>        // song, score, came to the end or failed
Game.Songs.Current / IsPaused / Position / Speed  // Current is null between songs
Game.Score.Changed / Current                      BandScore                 // points, streak, health, stars, accuracy, notes
Game.Notes.Hit / Missed / StreakBroken            NoteHit, NoteMiss, StreakBreak      // local human players only
Game.Menu.Opened / PageChanged / IsOpen / Page    MenuPage                  // Opened comes after every return to the menu
Game.Highway.Coloring                             Action<NoteColors>        // before a highway is built: colors[NoteColor.Green] = ...
Game.Party.Changed / Players / IsOpen / IsHost    PartyPlayer               // name, host, you; only looks
Game.UI.Toast(title, text)
await Game.UI.Message(title, text)      bool yes = await Game.UI.Ask(title, text, yes, no)
bool done = await Game.UI.Wait(title, text, waiting => work)    // page with a spinner, "Back" cancels
Sprite picture = await Game.UI.LoadPicture(png)                 await someUniTask.AsTask()
bool runs = await Game.UI.AskToInstall(modId, reason)           bool opened = await Game.UI.AskToOpen(address, reason)
```

Whatever Patchbay itself has to find out about the game for its own menus should end up here, so that
nobody has to look for it twice.

- Mods get plain records and structs, which stay valid. `Song.Entry`, `NotePlayer.Controller` and
  `MenuPage.Config` lead to the game's own objects.
- Every song goes from `Started` to either `Finished` or `Left`. A restart is `Left`, then `Started`.
  A band that fails in quickplay is asked first what to do: that is `Paused`, then `Resumed`, `Left`
  for a restart, or `Finished` with `Completed` = false if the player quits, because the game then
  shows the results. A song played to its end counts as completed, also with "no fail".
- `Started` comes before the first `Score.Changed` and the first note of a song.
- Singers are not judged by note, so `Game.Notes` reports their phrases, without lanes and index.
- Every group has `IsAvailable`. A group looks once, at the start of the game, whether the bindings
  have everything its code uses, and whether the game's enums still have the same numbers. If not, only this group is off and the log says why in one
  line. Its events can still be used, but nothing comes. After ten failing frames in a row a group
  goes off too.
- Handlers belong to the mod that adds them, as with `Events`: they rest and go with it, their
  exceptions carry its name, and after ten of them a handler is not called again. `Ready` waits for
  a resting mod. Work for `Score` and `Notes` is only done while somebody listens.
- Toasts come one after the other, dialogs too. Both wait until no song is played: a toast covers
  what the player looks at, and a dialog pauses the game. "Back", or a scene that ends, means no.
- A toast is shown once. The game keeps its toasts in one list for all scenes, and the one on the
  screen stays the first of it until it has left the screen. If the scene ends before that, Patchbay
  takes it out, because it would come again in the next scene. Only one that was still coming in stays,
  because nobody has seen it. Then Patchbay goes on with the others, which the game itself would not do.
- All texts are shown as they are. The game's labels obey tags such as `<size=900>` and escapes such
  as `\u003C`, so an invisible letter breaks both up.
- `Game.UI.Wait` opens a copy of the page the game shows while a host is not ready. Only one thing can be
  waited for at a time. If the page cannot be shown, such as during a song, the work is done without it.
- `AskToInstall` and `AskToOpen` (`Suggestions`) are requests to the launcher: `suggest` and `open`. It asks in
  a window of its own, because a mod could press every button that is inside of the game. The question for a mod
  comes from the store, not from who asks, names the sites that it and everything that comes with it connect to,
  and what was shown is what gets installed. An address is shown exactly as it is opened, with letters that look
  like others written out (`PageAddress`). There is one question at a time, none during a song, and a mod is not
  heard any more after three refusals.
- `Game.Highway` starts from the game's own colours before every highway, so a mod that is switched off
  leaves nothing behind. All highways share one list of colours and three pictures (`NotePictures`).
- `Game.Party` comes from the runtime, which reads the party anyway to compare lobby mods.

A "Mods" entry in the main menu opens a page of its own. `ModsPage` copies the game's settings page
before the page manager looks for its pages, so the camera moves to it and it works with everything the
game's menus work with. `PageRows` makes its rows from those of the settings: toggles, carousels,
sliders and buttons. The page shows every mod with its icon, version and state (running, switched off,
off in this party and why, failed and why), what it does (the `description` in its `manifest.json`),
who needs it, and its settings; what has no row of its own is only shown with the way to its file. A
toast says when a mod could not be loaded and when the party switches one off or on. The side comes
from the plan: a mod whose `party` list has its own id is a lobby mod. The box and the road case beside the entry
are Patchbay's own pictures, drawn by `assets/mods-pictures`. None of the game's art is in Patchbay.

**Mods are switched on and off in the launcher only.** While the game runs, they come in two ways: the player
chooses "Install" for the mods of a party, or says yes when a mod asks for another one. The runtime starts the
launcher's helper, which is the only one that changes an instance. It checks and plans as before a start and
answers with a new plan. Mods that can be loaded now are, the others wait for the next start, and the page
says so. An assembly cannot be unloaded, so a mod that has to go off for them rests like a lobby mod in a
party: no patches, events or coroutines, and `OnDeactivated`. For the running game a local mod stays as it is
installed, even if its file has been built again since (`Change::KeepLocal`), because another build needs a
restart.

**The Party menu** (`PartyMenu`) leaves two of the game's three buttons, "Create party" and "Join party",
and adds the join code to the page of the party. Creating, joining and inviting are the game's own calls,
but Patchbay waits for them: a page with a spinner (`WaitPage`) shows what is going on, and nothing else can be
started meanwhile. "Back" gives up at once; if the server still lets the player in, that party is left
again. When the server says no, the game's own message ("party full", "no longer available") comes right
away. Friends who accept an invitation of Steam in the menu see the same page.

The assembly is in the plan's `shared` list. The runtime calls `Patchbay.Internal.ModsMenu.Start`
after the mods are loaded, and goes on without the menu if that fails. It is built against the
bindings of a game (`-p:StageTour=<file>`, by default `.dev/StageTour.dll`).

Packages are made without the game. `crates/bindgen/examples/reference` turns `managed/StageTour.txt` into a
`StageTour.dll` that is only good for compiling: the types and members that `Patchbay.Game` and the example mods
use, with their signatures, constants and struct layouts, but no code. It also has the other overloads of these
methods and all operators, so that the compiler never quietly chooses another one than with the real bindings.
`scripts/reference.ps1` makes the text and proves that the compiled DLLs are the same with both, byte for byte.
The text looks like C#, but C# could not make this DLL: it has no way to name the methods of an event
`subscribe_X`, as the bindings do.

Rules learned from the game: `FinishSong` runs repeatedly, only the first call counts
(`_songEndHandled`); `Raise*` events also fire for bots and remote players; menu objects are rebuilt
on every scene change, so never keep them; wait until `LoadingManager.IsLoading` is false before
showing anything; dialog buttons do not close their dialog; the red button goes back only from
groups of buttons that were told so; Unity's time stands still during a pause, and so does
`Wait.Seconds`; the public part of an async method is often inlined, so hook its nested `MoveNext`
or a method with real callers.

Not part of the first version: custom songs, new venues, characters and pedals.

## Verified in the real game (build 27382270)

- .NET 10 runs inside the game, started by Rust through `coreclr_initialize`, on Unity's main thread
- an IL2CPP exception is caught by the native thunk and arrives as a value
- hook on `ExecuteTasks`: once per frame in every scene; clean shutdown
- plain Steam launch with `version.dll` in place: nothing but the pass-through is loaded
- `Patchbay.Game`: all events of a song (start, pause, restart, end), notes, streaks and score, menu
  pages, toasts and dialogs, driven by a probe mod with the game's own menu input
- the Mods menu with nine mods, one of them failed, with settings of all kinds and with a mod that
  the party switched off
- with a member taken out of the bindings, only the group that needs it is off
- the Mods page with icons and a setting, and messages in front of it; creating a party with the waiting page,
  its join code (hidden, shown, and found again through Steam) and leaving it; the internet of a mod, to a listed
  site and refused to another one; other colours of the notes in a song (2026-12-22). Not yet: joining with a code
