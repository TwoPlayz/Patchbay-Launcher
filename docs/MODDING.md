# Making mods for STAGE TOUR

This guide starts with nothing and ends with a mod that runs. You need to know a little C#: classes,
methods and `if`. You do not need to know Unity.

All examples here compile and pass the checker. Not all of them were played in the game. Patchbay is
version 0.1.

## What you need

1. **Both files of the [newest version](https://github.com/TwoPlayz/Patchbay-Launcher/releases/latest).**
   `Patchbay.exe` is the program for players. Start it once and let it add itself to the game, see
   [PLAYERS.md](PLAYERS.md). `Patchbay-Dev.zip` has the tools for authors. Unpack the whole file into a folder, for
   example `C:\Games\Patchbay-Dev`.
2. **The .NET 10 SDK**, from <https://dotnet.microsoft.com/download/dotnet/10.0>. Take the SDK, not the
   Runtime.
3. **An editor for C#**, for example Visual Studio, Rider, or VS Code with the C# Dev Kit.

The commands below are for `tools\patchbay.exe` from `Patchbay-Dev.zip`. Add the folder `tools` to your `Path`, so
that you can write `patchbay` in every terminal. Leave the folder `components` next to it. Use the same version of
both files, and replace both when there is a new one. Then type:

```
patchbay setup
```

This looks at your installed game and makes `StageTour.dll` from it, a C# view of the game. Your mod is
compiled against this file. It stays on your computer. Do not give it to others: it was made from the
game. After an update of the game run `patchbay setup` again.

If something does not work, `patchbay doctor` tells you what is missing.

## Your first mod

A mod has an id of two parts, your name and the name of the mod:

```
patchbay new zoe.fancy_glow
cd FancyGlow
patchbay build
patchbay run
```

`new` makes a folder with a small mod that works. `build` compiles and checks it. `run` starts the game
with it, and shows what the mods write to the log. Ctrl+C stops the messages, but not the game.

This is the code of the new mod:

```csharp
using RebirthClient.Common.Loading;

namespace ZoeMods;

/// <summary>The mod itself. Patchbay creates it once, on the first frame of the game.</summary>
public sealed class FancyGlowMod : Mod
{
    static Setting<bool> logLoading = null!;

    protected override void OnLoad()
    {
        // The player finds this under "Mods" in the main menu.
        logLoading = Settings.Bind("log_loading", true, "Write what the game is loading to the log");
        Log.Info("Hello, STAGE TOUR!");
    }

    // Your first patch. It runs after the game changed the text at the bottom of its loading screen.
    // Parameters are found by name: these two are those of the game's method.
    [After(typeof(LoadingScreen), nameof(LoadingScreen.UpdateStatusText))]
    static void AfterStatusChanged(string localizationKey, bool isInitialLoad)
    {
        if (logLoading) Patchbay.Log.Info($"loading {localizationKey}, first time: {isInitialLoad}");
    }
}
```

There is exactly one public class that derives from `Mod`. `using Patchbay;` is not necessary, the project
does it for you. A static method cannot use the `Log` of your mod class, so it writes `Patchbay.Log`. In
all other classes, `Log` alone is enough.

After the first `patchbay build` you can also build in your editor. The problems the checker finds are
then in the editor's list of errors. The file `Patchbay.Local.props` holds the paths of your computer. Do
not share it.

Three finished mods are in [examples](../examples): `HelloStage` uses only events and settings,
`LoadingTips` has a patch, `HighwayColors` gives the notes other colours. To try them, take the finished files from
the folder `mods` in `Patchbay-Dev.zip`, and drop them on the window of Patchbay.

## The manifest

`patchbay.toml` says what your mod is. This one uses almost everything there is:

```toml
[mod]
id = "zoe.applause"                    # author.name. Never change it later
name = "Applause"
version = "1.2.0"                      # always three numbers
description = "Tells you how often you have played a song."
authors = ["Zoe"]
license = "MIT"                        # optional
website = "https://example.org/zoe"    # optional, only https
tags = ["ui", "stage"]                 # up to five, from a fixed list
side = "client"                        # or "lobby", see below
icon = "icon.png"                      # PNG with 256 x 256 pixels
readme = "README.md"                   # players read it before they install

[code]
main = "Applause.dll"                  # the DLL with your Mod class
libraries = []                         # other DLLs in your package

[dependencies]                         # installed together with your mod
"zoe.tally" = ">=0.1, <0.2"

[optional]                             # used if the player has it
"zoe.encore" = ">=0.1"

[conflicts]                            # never switched on together with it
"sam.silence" = { version = "*", reason = "it hides all messages" }

[game]
patchbay = ">=0.1, <0.2"               # the versions of Patchbay you support
```

- Both parts of the id have 2 to 32 characters: `a` to `z`, digits and `_`. They start with a letter.
- A version you need is always written with a sign: `">=1.2, <2"` or `"^1.2"`. `"1.2"` alone is an error,
  because it is not clear what it means.
- Players read the description before they install your mod, and in the Mods menu.
- The tags are audio, charts, content, controls, fix, gameplay, library, practice, stage, tools, ui and
  visual.
- A misspelled key is an error. Patchbay does not guess.

## OnLoad and the other moments

`OnLoad` is where your mod begins. It runs once, on the first frame of the game, after the mods you
depend on. You can use the game there. If `OnLoad` throws an exception, your mod is switched off and the
player sees it in the Mods menu. Do nothing in the constructor: the game is not ready then.

| Moment | When |
|---|---|
| `OnLoad()` | once, on the first frame |
| `Game.Ready` | once, when the player can use the main menu |
| `Events.Update`, `Events.LateUpdate` | every frame, with the seconds since the last one |
| `Events.SceneLoaded` | after the game loaded a scene |
| `OnDeactivated()`, `OnActivated()` | a party switches your mod off and on again |
| `Events.Quit`, `OnUnload()` | the game closes |

You never remove a handler yourself. Patchbay does it when your mod is switched off. An exception in a
handler or patch goes to the log with the name of your mod, and the game goes on. After ten exceptions
Patchbay stops calling that handler or patch.

## Settings, songs and messages

Every example from here on is a mod of its own. It cannot be in the folder of another mod, because then both
would be compiled as one. Go back with `cd ..`, type `patchbay new zoe.after_song`, and replace the code in
`AfterSongMod.cs`. This mod says something after every song:

```csharp
namespace ZoeMods;

public enum Tone { Friendly, Short }

public sealed class AfterSongMod : Mod
{
    protected override void OnLoad()
    {
        var enabled = Settings.Bind("enabled", true, "Show a message after every song");
        var tone = Settings.Bind("tone", Tone.Friendly, "How the message sounds");
        var goal = Settings.Bind("goal", 90, "Notes in percent you want to hit", min: 50, max: 100);
        var name = Settings.Bind("name", "", "Your stage name. It can stay empty");

        // The longest streak of anybody at this computer.
        int longest = 0;
        Game.Songs.Started += song =>
        {
            longest = 0;
            Log.Info($"{song.Artist} - {song.Title}, {song.Mode}");
        };
        Game.Notes.StreakBroken += streak => longest = Math.Max(longest, streak.Length);

        Game.Songs.Finished += result =>
        {
            if (!enabled || !result.Completed) return;
            string title = result.Score.Accuracy * 100 >= goal ? "You did it!" : "Nearly there";
            string text = $"{result.Score.Points:N0} points";
            if (longest > 0) text += $", longest lost streak {longest}";
            if (tone.Value == Tone.Friendly && name.Value != "") title += $" {name}";
            Game.UI.Toast(title, text);
        };
    }
}
```

**Settings** can be `bool`, a number, a text or an enum. The player finds them under "Mods" in the main
menu. A `bool` is a switch there and an enum is a choice. A number with `min` and `max` gets "More" and
"Less". Texts, and numbers without both limits, are only shown there. The player changes them in
`settings.toml` in the data folder of the mod, while the game is closed. Patchbay saves everything by
itself.

A setting can be used like its value, as in `if (enabled)`. `Changed` tells you about a new value. Bind
every setting once and keep the object: the same name a second time is an error.

`Settings.AddButton("Forget my records", () => ...)` adds a button of your own below the settings.

**`Patchbay.Game`** is the part of the mod API that knows STAGE TOUR. Use it wherever you can. It is made
to survive updates of the game that would break a patch.

| | |
|---|---|
| `Game.Songs` | `Started`, `Paused`, `Resumed`, `Finished`, `Left`, and `Current`, `IsPaused`, `Position`, `Speed` |
| `Game.Score` | `Changed` and `Current`: points, streak, health, stars, accuracy, notes |
| `Game.Notes` | `Hit`, `Missed`, `StreakBroken`, for the people at this computer |
| `Game.Menu` | `Opened`, `PageChanged`, and `IsOpen`, `Page` |
| `Game.Highway` | `Coloring`: the moment to choose the colours of notes and buttons |
| `Game.Party` | `Players` with their names and who is the host, `IsOpen`, `IsHost`, `Changed` |
| `Game.UI` | `Toast` for a short note, `Message` for one the player closes, `Ask` for a question, `Wait` for a page with a spinner, `LoadPicture` for a PNG file |

- Every song that `Started` ends with `Finished` or with `Left`. A restart is `Left`, then `Started`.
- `Finished` also comes if the band failed and the player did not try again. Then `Completed` is false.
- Notes come many times per second. Do little work there.
- `Message` and `Ask` wait until no song is played.
- `Coloring` comes before every highway is built. The next one has the game's colours again, so there is
  nothing to undo.
- If an update of the game breaks one of these groups, its `IsAvailable` is false, its events do not come,
  and the rest goes on.

The game has a namespace called `Song`. So if you need the name of the type, write `Patchbay.Song`.

## Finding something in the game

`patchbay api` searches the types and methods of your installed game:

```
> patchbay api LoadingScreen
RebirthClient.Common.Loading.LoadingScreen  (class)
    TMP_Text _statusText
    Image _backgroundImage
    UniTask Show()
    UniTask Hide()
    void UpdateStatusText(string localizationKey, bool isInitialLoad)
    void .ctor()   [cannot be patched: 362 other methods have the same code, see PB3003]
```

(Some lines are left out here.) The first line has the namespace for your `using`. Search for a word you
see on the screen, or for what something does: `Highway`, `Loading`, `Stars`. A part of a name is enough.

`patchbay api` shows names and types, but not what a method does. Names help, and trying helps: write a
patch that only writes to the log, and look when it runs.

Everything is public in C#, also private fields such as `_statusText`. Two kinds of names are different:

- The game has its own types of .NET. Their names begin with `Il2Cpp`.
- Types with type parameters have the number of them at the end.

So what `patchbay api` shows as `List<T>` is `Il2CppSystem.Collections.Generic.List_1<T>` in your code. You
can use it with `foreach`, `Count` and `[i]`. A dictionary is `Dictionary_2<TKey, TValue>`.

## Patches

A patch is a static method that runs before, after or instead of a method of the game. Patchbay finds all
patches in your main DLL by their attributes. These are from one mod, which starts like this:

```csharp
using RebirthClient.Campaign;
using RebirthClient.Common.Loading;
using RebirthClient.Common.Menu;

namespace ZoeMods;

public sealed class StageMannersMod : Mod
{
    public static Setting<bool> ShowClock = null!, QuietCrowd = null!;

    protected override void OnLoad()
    {
        ShowClock = Settings.Bind("show_clock", true, "Show the time on the loading screen");
        QuietCrowd = Settings.Bind("quiet_crowd", true, "No cheering in the menus of a tour");
    }
}
```

The patches are in a `static class Patches` below it. **After** runs when the method of the game is done:

```csharp
[After(typeof(LoadingScreen), nameof(LoadingScreen.UpdateStatusText))]
static void AddClock(LoadingScreen self)
{
    if (StageMannersMod.ShowClock) self._statusText.text += $" ({DateTime.Now:t})";
}
```

**Before** runs first. It can leave out the game's method:

```csharp
[Before(typeof(TourCrowdAmbience), nameof(TourCrowdAmbience.PlayCheer))]
static Flow BeforeCheer() => StageMannersMod.QuietCrowd ? Flow.Skip : Flow.Continue;
```

It can also change what the method gets. Take the parameter with `ref`:

```csharp
[Before(typeof(TourCrowdAmbience), nameof(TourCrowdAmbience.PlayBed))]
static void NeverAngry(ref float mood)
{
    if (mood == TourCrowdAmbience.NEGATIVE_MOOD) mood = TourCrowdAmbience.NEUTRAL_MOOD;
}
```

**Replace** runs instead of the method. `original` still runs the method of the game, as often as you like.
This one does not take the same stage twice in a row:

```csharp
static VenueIndex last;

[Replace(typeof(LoadingRoutineHelpers), nameof(LoadingRoutineHelpers.GetRandomFallbackVenue))]
static VenueIndex AnotherStage(Original<VenueIndex> original)
{
    var venue = original.Invoke();
    for (int i = 0; venue == last && i < 10; i++) venue = original.Invoke();
    last = venue;
    return venue;
}
```

Use Before and After if you can. Several mods can do that with the same method. Two mods that replace the
same method cannot be started together.

If the game has several methods with one name, add the types of the parameters:

```csharp
[After(typeof(StarsContainer), nameof(StarsContainer.Initialize), typeof(int))]
static void AfterStars(int starsAchieved) => Log.Info($"{starsAchieved} stars");
```

The rules for the parameters of a patch:

- They are matched by name. Take only what you need, in any order.
- `ref` lets you change a value of the game. To only look at it, write neither `ref` nor `in`, also if the
  game has one of them there.
- `self` is the object the method was called on. Static methods have none.
- `result` is what the method returned, in an After patch. With `ref result` you change it. A Before patch
  that skips a method with a result has to set `ref result`.
- `original` is only for Replace: `Original` for a method that returns nothing, else `Original<T>`.
- Always write `nameof(...)`. Then the compiler finds a wrong name already.
- A constructor is `".ctor"`, a property is `"get_Name"` or `"set_Name"`.
- A field cannot be patched. Patch a method that uses it. There you can read and change it, for example
  with `self._statusText`.

Some methods cannot be patched. The checker tells you which, and why. If a patch is fine for the checker
but never runs, the compiler of the game may have built a short method into the methods that call it. Then
patch one of those.

## Waiting: coroutines and await

Never use `Thread.Sleep`: it stops the whole game. A coroutine waits over many frames. `await` waits for an
answer or for work on another thread.

```csharp
using System.Collections;

namespace ZoeMods;

public sealed class BreakTimeMod : Mod
{
    protected override void OnLoad()
    {
        var minutes = Settings.Bind("minutes", 45, "Remind me after so many minutes", min: 10, max: 180);
        var reminder = StartCoroutine(Remind(minutes));

        Game.Ready += async () =>
        {
            // Waits for the answer. The game goes on meanwhile.
            if (await Game.UI.Ask("Break Time", "Shall I remind you to take a break?", "Yes", "Not today")) return;
            reminder.Stop();
        };

        Game.Songs.Finished += async result =>
        {
            // Another thread does the slow part, so that the game does not stutter.
            string text = await Task.Run(() => SlowWork(result.Song.Title));
            // Here the code is on the main thread again and may use the game.
            Game.UI.Toast("Break Time", text);
        };
    }

    IEnumerator Remind(Setting<int> minutes)
    {
        while (true)
        {
            yield return Wait.Seconds(minutes * 60);
            yield return Wait.Until(() => Game.Songs.Current is null);
            Game.UI.Toast("Break time", "Stretch your fingers");
        }
    }

    static string SlowWork(string title) => $"{title.Length} letters";
}
```

- `yield return` takes `Wait.Seconds`, `Wait.Frames`, `Wait.Until`, or `null` for the next frame.
  `Wait.Seconds` stands still while the game is paused.
- To wait for another method with `yield return`, write `yield return Other();`. If `Other` fails, both stop.
  `yield return StartCoroutine(Other());` works too, as in Unity. Then your method goes on however the other
  one ends, also if it was stopped or failed. Two that wait for each other are a mistake, and the log says so.
- The game may only be used on the main thread and inside of patches. On another thread you get an
  exception that says so. `MainThread.Run(...)` or `await MainThread.NextFrame()` bring you back.
- Many methods of the game return a `UniTask`. `await game.DoSomething().AsTask()` waits for it.

If the player has to wait for something in the menu, show it. This opens a page with a spinner. The player can
go back, which cancels the work:

```csharp
namespace ZoeMods;

public sealed class WordCountMod : Mod
{
    protected override void OnLoad() => Settings.AddButton("Count my words", async () =>
    {
        int count = 0;
        bool isDone = await Game.UI.Wait("Word count", "Reading...", async waiting =>
        {
            for (int part = 1; part <= 10; part++)
            {
                waiting.Text = $"Part {part} of 10";
                // Ends early if the player goes back.
                await Task.Delay(200, waiting.Token);
                count += part;
            }
        });
        if (isDone) Game.UI.Toast("Word count", $"{count} words");
    });
}
```

## Objects of the game

Objects of the game look like normal C# objects, with a few differences. These lines are inside of `OnLoad`,
and the file needs `using RebirthCommon.Song;` and `using UnityEngine;`:

```csharp
Game.Songs.Started += song =>
{
    // The game's own object behind the song, for everything Patchbay.Game does not have.
    var entry = song.Entry.Cast<SongEntry>();
    Log.Info($"{entry.Song.Name.Original}, {entry.Song.SongLength} ms");
};

Events.SceneLoaded += scene =>
{
    // Compare objects of Unity with ==. A destroyed one still exists in C#.
    var camera = Camera.main;
    if (camera == null) return;
    Log.Info($"{scene.Name} is seen by {camera.name}");
};

// The game calls this directly, so it has to look at IsActive itself.
Application.focusChanged += focused =>
{
    if (IsActive) Log.Info(focused ? "welcome back" : "see you");
};
```

- `Is<T>()`, `As<T>()` and `Cast<T>()` look at an object as another type of the game. `As` gives `null` if
  it does not fit, `Cast` throws. Use them for interfaces too.
- Arrays are `Il2CppArray<T>`. You can go through them with `foreach`, and `ToArray()` makes a C# array.
- Some structs of the game are classes in C#. If you change a copy, put it back where it came from.
- The game cannot create classes of your mod. So do not derive from `MonoBehaviour`. `Events.Update` and
  `StartCoroutine` do the same work.
- Menus are built again after every song. Do not keep their objects.
- Unity throws away pictures and materials that nothing in the game uses, also yours. Set their `hideFlags`
  to `HideFlags.DontUnloadUnusedAsset` to keep them. `Game.UI.LoadPicture` does that for you:
  `Sprite cover = await Game.UI.LoadPicture(ReadContentBytes("cover.png"));`

## Using another mod

This is a mod for other mods. It counts how often a song was finished:

```csharp
namespace ZoeMods;

public sealed class TallyMod : Mod
{
    protected override void OnLoad() => Game.Songs.Finished += result => Tally.Add(result.Song);
}

/// <summary>What other mods can use.</summary>
public static class Tally
{
    static readonly Dictionary<string, int> Songs = [];

    internal static void Add(Patchbay.Song song) => Songs[song.Id] = Count(song) + 1;

    /// <summary>How often a song was finished since the game was started.</summary>
    public static int Count(Patchbay.Song song) => Songs.GetValueOrDefault(song.Id);
}
```

A second mod uses it. It needs three things.

1. The dependency, in `patchbay.toml`. Then the player gets both mods, and Tally is loaded first:

   ```toml
   [dependencies]
   "zoe.tally" = ">=0.1, <0.2"
   ```

2. The DLL, in the `.csproj`. `Private="false"` keeps it out of your package, because the player has it
   from the other mod. If the mod is not yours, take the DLL out of its `.patchbay` file, which is a zip
   file.

   ```xml
   <ItemGroup>
     <Reference Include="../Tally/bin/Tally.dll" Private="false" />
   </ItemGroup>
   ```

3. The mod itself on your computer, so that the checker can look into it. Run `patchbay pack` in the folder
   of Tally and install the file:

   ```
   patchbay install ../Tally/bin/zoe.tally-0.1.0.patchbay
   ```

Now you can write:

```csharp
namespace ZoeMods;

public sealed class EncoreMod : Mod
{
    protected override void OnLoad() => Game.Songs.Finished += result =>
    {
        int times = Tally.Count(result.Song);
        if (times > 1) Game.UI.Toast("Encore!", $"{result.Song.Title}, for the {times}. time");
    };
}
```

A mod under `[optional]` may be missing. Ask first:

```csharp
// Encore shows the number already.
if (Mods.IsLoaded("zoe.encore")) return;
```

If you use classes of an optional mod, do it in a method of its own, and call that method only if the mod is
loaded.

If others use your mod, everything public in it is a promise. Raise the first number of your version when
you break it. While the first number is 0, raise the second one.

A DLL that is not a mod, for example from NuGet, is part of your package. It has to be in `bin\` and in
`libraries`. For NuGet, set `<CopyLocalLockFileAssemblies>true</CopyLocalLockFileAssemblies>` in the
`.csproj`.

## Client or lobby

`side` in the manifest says who needs your mod when friends play together.

- **`client`**: only the player who wants it. Looks, sounds, menus, tools. It works in every party. But if
  it needs a lobby mod, it goes off together with it.
- **`lobby`**: everybody in the party. It changes what is played: notes, charts, scoring, health, song
  speed. In a party it is on only if every member has the same version of it, and every member is a Steam
  friend of the host. They do not have to be friends of each other. The settings of the host count for
  everybody.

The checker looks at your code. A client mod that changes what is played is an error. For a player who is
alone, there is no difference.

This lobby mod makes the crowd more patient:

```csharp
using RebirthCommon.Engine;
using RebirthCommon.Parsing;
using UnityEngine.InputSystem;

namespace ZoeMods;

public sealed class KindCrowdMod : Mod
{
    public static Setting<float> Loss = null!;

    protected override void OnLoad()
    {
        // In a party the host's value counts for everybody.
        Loss = Settings.Bind("loss", 0.5f, "How fast the crowd loses its patience. 1 is normal", min: 0.1f, max: 1f);
        // Everybody keeps the own value of this one.
        var tell = Settings.Bind("tell", true, "Show a message when the value changes", personal: true);

        Loss.Changed += value =>
        {
            if (tell) Game.UI.Toast("Kind Crowd", $"Patience lost: {value:P0}");
        };

        Events.Update += _ =>
        {
            if (Keyboard.current is not { } keys) return;
            if (keys.f6Key.wasPressedThisFrame) Loss.Value = Loss.Own - 0.1f;
            if (keys.f7Key.wasPressedThisFrame) Loss.Value = Loss.Own + 0.1f;
        };

        normal = HealthBar.CollateralDamageInterval;
        HealthBar.CollateralDamageInterval = normal * 2;
    }

    // How often a friend who has failed costs the others health.
    Microseconds normal;

    protected override void OnActivated() => HealthBar.CollateralDamageInterval = normal * 2;

    protected override void OnDeactivated() => HealthBar.CollateralDamageInterval = normal;
}

static class Patches
{
    [Before(typeof(HealthBar), nameof(HealthBar.DecreaseHealth))]
    static void LoseLess(ref int healthLoss) => healthLoss = (int)MathF.Ceiling(healthLoss * KindCrowdMod.Loss);
}
```

What a lobby mod has to pay attention to:

- **Bind all settings in `OnLoad`, and the same ones on every computer**: same names, types, default values
  and limits. If they differ, Patchbay thinks that your friends have another build of the mod, and it
  stays off. So do not let a default value depend on the screen, the language or a file.
- **Use `personal: true` for what is only for one player**: colours, sounds, keys, and numbers your mod
  changes all the time. Texts are always personal.
- **Give every number `min` and `max`.** In a party the value comes from another player.
- **`Value` is the value that counts.** For a guest it is the host's, and setting it does nothing. `Own` is
  the player's own value. If a key changes a setting step by step, start from `Own`, as above. The value of
  the host counts a little later, and two quick steps would be one otherwise.
- **Undo your changes in `OnDeactivated`, and do them again in `OnActivated`.** Patches, events and
  coroutines rest by themselves. What you wrote into the game does not. Undo it before the first `await`: a
  song may start right after, and what follows an `await` runs only when the mod is on again.
- **Look at `IsActive`** in code that Patchbay does not call: buttons, events of the game, own threads,
  `Progress<T>`.

A lobby mod is switched on or off only between songs. The host's changes also count only between songs. When
the last friend has joined, it takes up to about half a minute until the mod is on. Wait for that when you
test.

This was tested with a simulation of parties, but nobody has tried it in a real party yet. If you do,
please tell what happened.

## The sandbox and files

Mods run in a sandbox. They can change the game, but they cannot open the player's files, start programs or
reach anything else on the PC. A mod can only use the internet for the sites it lists. The checker refuses a mod
that tries more, when you build it and on the computer of every player. There is no permission to ask for. Most
mods never notice it.

| Not possible | Use instead |
|---|---|
| `File`, `Directory`, `FileStream`, the Windows registry | `ReadContentText`, `ReadDataText`, `WriteDataText` and so on, see below |
| `Texture2D` or sound from a path, `AssetBundle`, `Addressables` | `Game.UI.LoadPicture(ReadContentBytes("cover.png"))` for pictures |
| `HttpClient`, `ClientWebSocket`, sockets, `UnityWebRequest` | `Internet` of the mod class, and `[internet]` in `patchbay.toml`, see the next chapter |
| `Process.Start`, `Application.OpenURL` | `Game.UI.AskToOpen`, which asks the player |
| the clipboard, the microphone, a screenshot to a file | nothing |
| `unsafe`, pointers, `Marshal`, `[DllImport]`, `NativeArray` | arrays and `Span<T>` |
| `Il2CppArray<T>.AsSpan` | the indexer, or `ToArray` |
| reflection by name, `Activator`, `dynamic` | the types of `StageTour.dll`: private parts of the game are public there |
| `SendMessage`, `Invoke` or `StartCoroutine` with a name | call the method, or `StartCoroutine` of the mod class |
| `JsonUtility`, `PlayerPrefs` | `JsonDocument`, `JsonNode` or `JsonSerializer` of .NET, and `WriteDataText` |
| `JsonSerializer` with an object of the game, `object`, a type parameter or a `JsonSerializerContext` | a class or record of your own with numbers, texts and lists. Copy what you need into it |
| the login, ids of accounts, friend codes, the key of a party | `Game.Party` for the names of the players |
| a patch that changes a path, an address or raw memory | patch the function that uses the result |

If you need something harmless that is refused, open an issue. The files of your own mod are open to you with the
methods of the mod class:

```csharp
namespace ZoeMods;

public sealed class SongDiaryMod : Mod
{
    protected override void OnLoad()
    {
        // From the package: the file content/words.txt of the project.
        string[] words = ReadContentText("words.txt").Split(['\r', '\n'], StringSplitOptions.RemoveEmptyEntries);

        Game.Songs.Finished += result =>
        {
            // From the data folder of the mod. The text is null if there is no such file yet.
            string? diary = ReadDataText("diary.txt");
            WriteDataText("diary.txt", $"{diary}{DateTime.Now:g}  {result.Song.Artist} - {result.Song.Title}\n");
            Game.UI.Toast("Written down", words[Random.Shared.Next(words.Length)]);
        };
    }
}
```

Everything in the folder `content` of your project becomes a part of the package. The data folder stays when
the mod is updated. `WriteDataText` always replaces the whole file. For files that are no text there are
`ReadContentBytes`, `ReadDataBytes` and `WriteDataBytes`. A mod can keep up to 256 MB and 10000 files. If there
would be more, writing throws an `IOException`. Files that Windows runs, such as `.exe`, `.bat`, `.js` or `.lnk`,
cannot be written at all: that is an `ArgumentException`.

Some parts of the game are closed to all mods, and the checker refuses them: achievements, official
leaderboards, purchases, unlocks, matches with strangers, the game's online service, the player's account and
the protected files.

## The internet, other mods and web pages

A mod can use the internet through `Internet`, a member of the mod class. It reaches only the sites that
`patchbay.toml` lists, and players see that list before they install the mod:

```toml
[internet]
hosts = ["irc-ws.chat.twitch.tv"]
```

List up to ten exact names in lowercase, such as `api.twitch.tv`, without `https://`, a port, a path or `*`.
`twitch.tv` does not include `api.twitch.tv`. Numbers such as `192.168.0.1` and names of the player's own network
are not possible (`PB1018`). If you use `Internet` without a list, the checker tells you (`PB4006`), and also if you
list sites and never use it (`PB4007`). List only what you need: players see it as "It connects to
irc-ws.chat.twitch.tv.", and an update that adds a site says so before it is installed.

This mod shows the chat of a Twitch channel. Reading it needs no account:

```csharp
namespace ZoeMods;

public sealed class ChatMod : Mod
{
    Setting<string> channel = null!;

    protected override void OnLoad()
    {
        channel = Settings.Bind("channel", "", "Twitch channel");
        channel.Changed += _ => Start();
        Start();
    }

    // Its connections were closed when the mod was switched off.
    protected override void OnActivated() => Start();

    InternetSocket? chat;

    async void Start()
    {
        chat?.Dispose();
        string name = channel.Value.Trim().ToLowerInvariant();
        if (name.Length == 0) return;
        try
        {
            var mine = chat = await Internet.Connect("wss://irc-ws.chat.twitch.tv");
            await mine.Send("NICK justinfan12345");
            await mine.Send($"JOIN #{name}");
            // The text is null when the connection is closed.
            while (await mine.Receive() is { } text)
            {
                foreach (string line in text.Split("\r\n", StringSplitOptions.RemoveEmptyEntries))
                {
                    // Such as ":ann!ann@ann.tmi.twitch.tv PRIVMSG #zoe :Hello!"
                    if (line.StartsWith("PING")) await mine.Send($"PONG{line[4..]}");
                    else if (line.Split(" PRIVMSG ", 2) is [var who, var what]) Game.UI.Toast(who.TrimStart(':').Split('!')[0], what[(what.IndexOf(':') + 1)..]);
                }
            }
        }
        catch (InternetException problem)
        {
            Log.Warn($"No chat: {problem.Message}");
        }
    }
}
```

- `await Internet.GetText("https://...")` loads a text such as JSON, and `GetBytes` a file such as a picture.
  `Send` does everything else. All three take headers, for example for a key the player got from the site.
- Only `https://` and `wss://` work. A site can only lead on to sites that are on your list too. The player's
  own network is closed.
- One answer can have up to 32 MB. A mod can start up to 300 requests per minute and keep four connections open.
- Never put a secret of yours into a mod. Everybody can read a package.
- What comes from the internet was written by strangers. Look at it before you use it.

A mod cannot install anything or open a web page by itself, but it can ask the player:

```csharp
namespace ZoeMods;

public sealed class HelperMod : Mod
{
    protected override void OnLoad()
    {
        Settings.AddButton("Get better drums", async () =>
        {
            if (await Game.UI.AskToInstall("zoe.better_drums", "It shows your drum hits.")) Log.Info("Better Drums runs");
        });
        Settings.AddButton("Get OBS", () => _ = Game.UI.AskToOpen("https://obsproject.com/download", "It records your show."));
    }
}
```

Both questions come in a window of Patchbay in front of the game, so that no mod can press "Yes" itself.
`AskToInstall` only knows mods from the store. The player sees what would come with it, Patchbay installs it with
the usual checks, and it runs right away. `AskToOpen` shows the whole address and opens it in the browser, so for
a program the player decides there whether to download it. If somebody says no three times, your mod is not heard
again until the next start of the game. So ask when the player wants something, not in `OnLoad`.

## Build, check, and read an error

`patchbay build` compiles and checks. `patchbay check` only checks the DLL of your last build, and tells you
if you changed the code since then. So after a change of the code, use `build`. Here is a mistake:

```
error[PB3001]: `LoadingScreen` has no method `UpdateStatusTxt`
  --> FancyGlowMod.cs:19:5
   |
19 |     [After(typeof(LoadingScreen), "UpdateStatusTxt")]
   |     ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^
   |
   = help: did you mean `UpdateStatusText`?
```

1. The first line has a code and says what is wrong.
2. The arrow has the file, the line and the column.
3. `help` says how to solve it. `note` gives more facts.

`patchbay explain PB3001` tells you more about a code, with an example. Codes that begin with PB1 are about
the manifest and the package, PB2 about the game, PB3 about patches, PB4 about the sandbox and safety, PB5
about other mods, PB6 about the installation.

An `error` has to be solved, else the mod does not start. A `warning` does not stop it.

**After an update of the game**, run `patchbay setup`. Then check the file you have published, for example
`patchbay check published/zoe.fancy_glow-0.1.0.patchbay`. If there is no error, it goes on working. If there
is one, run `patchbay build`, solve what it lists, raise the version and publish it.

Do not only build again. The compiler copies some values of the game into your DLL, so a new build can be
fine while the published file is broken. Keep a copy of every file you publish. `bin` is a folder of the
compiler, and a program that cleans up may empty it.

## Run, pack, publish

`patchbay run` puts your mod into an instance of its own, called `dev`. Your other instances do not change.
Mods you ran before stay in it. `patchbay list -i dev` shows them, and `patchbay remove <id> -i dev` takes
one out.

The settings of your mod are in `%LOCALAPPDATA%\Patchbay\instances\dev\data\<id>`, the last log is
`%LOCALAPPDATA%\Patchbay\logs\dev.log`.

`patchbay pack` makes the file for players:

```
patchbay pack
patchbay info bin/zoe.fancy_glow-0.1.0.patchbay
```

If a file of this version is in `bin` already and the mod has changed since, `pack` does not write over it:
others may have that file. Raise the version. If nobody has the file, delete it. `patchbay run` never touches
the files in `bin`.

Before you give it away: write the README and the description in your own words, make an icon, and raise the
version. In the package are your DLL, the icon, the README, a `LICENSE` file if there is one, and the folder
`content`. Look at the list of files that `patchbay info` shows. Never put files of the game or songs into
it.

Friends can add the file in Patchbay with "Add a file" or by dropping it on the window. For a lobby mod,
give everybody the same file. If each of you compiles it, it may count as another build. With another file in
`content` it always does.

**Publishing.** Mods in the browser of Patchbay come from
[patchbay-mods](https://github.com/TwoPlayz/patchbay-mods). Its README says all of this in detail:

1. Upload the `.patchbay` file to an address that stays, for example a release on GitHub.
2. In the repository, add a small file with the address and the SHA-256 that `patchbay pack` printed. With
   your first mod, add yourself to `authors.toml`, too. Then open a pull request.
3. Checks run by themselves. They are the ones of `patchbay check`. After that, a maintainer looks at it and
   accepts it, and a few minutes later it is in the browser.

A published version never changes. For a correction, publish a new one. Some versions are read by a person
and get the label "Reviewed". The others get "Checked", which only means that a program found nothing wrong.

## If you come from BepInEx or MelonLoader

Old mods do not run in Patchbay. They have to be ported. The ideas are the same, so this is often quick for
a small mod. Patchbay does not work together with another loader in the same game folder.

| BepInEx, MelonLoader | Patchbay |
|---|---|
| `BasePlugin`, `MelonMod` | `Mod` |
| `Load`, `OnInitializeMelon` | `OnLoad` |
| `[BepInPlugin]`, `[MelonInfo]`, `[BepInDependency]` | `patchbay.toml` |
| `Config.Bind`, `MelonPreferences` | `Settings.Bind`, with a menu in the game |
| `[HarmonyPatch]` and `PatchAll` | the attributes alone |
| `[HarmonyPrefix]`, `return false` | `[Before]`, `return Flow.Skip` |
| `[HarmonyPostfix]` | `[After]` |
| a prefix that always returns false | `[Replace]`, with `original` |
| `__instance`, `__result` | `self`, `result` |
| the folder `interop`, `Il2CppAssemblies` | `StageTour.dll` |
| `TryCast<T>()`, `Cast<T>()` | `As<T>()`, `Cast<T>()` |
| `AddComponent` with a class of your own | not possible. Use `Events.Update` or a coroutine |
| `AccessTools`, `Traverse` | not needed, everything is public |
| Transpilers | not possible: the game is native code |

What is new:

- The checker compares your mod with the installed game before the game starts. Most mistakes never reach
  the log.
- Types have the same names as in the game. Only `System`, `Microsoft` and `Mono` begin with `Il2Cpp`, and
  types with type parameters have a number, as in `List_1<T>`.
- A mod says if it is for one player or for the whole party.
- Mods run in a sandbox. The player's files and other programs are out of reach, and the internet is only open
  for the sites a mod lists.
- Mods come as one `.patchbay` file. Players do not copy DLLs into folders.
