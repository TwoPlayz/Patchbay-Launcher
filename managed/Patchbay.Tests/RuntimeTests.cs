using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Text.Json;
using Game;
using Patchbay.Internal;
using Patchbay.Interop;
using Patchbay.Runtime;

namespace Patchbay.Tests;

/// <summary>A whole session: the loader's call, frames, scenes and the end of the game, with real mod files.</summary>
internal static class RuntimeTests
{
    static RuntimeTests() => InteropTests.Start();

    static readonly string Session = Path.Combine(TestFiles.Run, "session.json");
    static readonly string Data = Path.Combine(TestFiles.Run, "data"), Home = Path.Combine(TestFiles.Run, "home of Patchbay");

    static object Mod(string id, string? project, params string[] uses) => new
    {
        needed_by = Array.Empty<string>(), hosts = Array.Empty<string>(),
        id, name = project ?? "Songs", version = "1.0.0", folder = Folder(id), uses, capabilities = Array.Empty<string>(),
        // Beta is a lobby mod, and Songs is a client mod that needs it.
        party = id switch { "test.beta" or "test.gamma" => ["test.alpha", id], "test.songs" => ["test.alpha", "test.beta"], _ => Array.Empty<string>() },
        code = project is null ? null : new { main = File(TestFiles.Built($"Mods/{project}", project)), libraries = project == "Fails" ? [File(TestFiles.Built("Mods/Alpha", "Alpha"))] : Array.Empty<object>() },
    };

    static object File(string path) => new { path, sha256 = Convert.ToHexStringLower(SHA256.HashData(System.IO.File.ReadAllBytes(path))) };

    /// <summary>With the list of its files. Only that of Songs is lost.</summary>
    static string Folder(string id)
    {
        string folder = Directory.CreateDirectory(Path.Combine(TestFiles.Run, "mods", id)).FullName;
        if (id != "test.songs")
            System.IO.File.WriteAllText(Path.Combine(folder, "manifest.json"), $$"""{ "manifest": { "description": "This is {{id}}." }, "files": {} }""");
        return folder;
    }

    static readonly object[] PlannedMods =
    [
        Mod("test.alpha", "Alpha"), Mod("test.beta", "Beta", "test.alpha"), Mod("test.broken", "Broken"),
        Mod("test.needs", null, "test.broken"), Mod("test.fails", "Fails"), Mod("test.songs", null),
    ];

    static object Off(string id) => new { id, name = "Gamma", version = "1.0.0", folder = Folder(id), is_lobby = true };

    static string Plan() => JsonSerializer.Serialize(new
    {
        format = 2,
        instance = "default",
        mode = new
        {
            kind = "play", dotnet = "", framework = Array.Empty<string>(),
            runtime = File(typeof(Entry).Assembly.Location),
            shared = new[] { File(typeof(Mod).Assembly.Location), File(TestFiles.Bindings), File(TestFiles.GameApi) },
            session = Session,
            data = Data,
            mods = PlannedMods,
            off = new[] { Off("test.gamma") },
            helper = new { program = Environment.ProcessPath, home = Home },
        },
        log = "",
    });

    static unsafe uint Start(string plan)
    {
        fixed (char* text = plan)
            return ((delegate* unmanaged[Cdecl]<HostApi*, Text, uint>)&Entry.Start)(FakeIl2Cpp.Host(), new Text { Start = text, Length = (nuint)plan.Length });
    }

    static string Log(string mod)
    {
        lock (FakeIl2Cpp.Log) return string.Join('\n', FakeIl2Cpp.Log.Where(line => line.Contains($"[{mod}]")));
    }

    static JsonElement Status() => JsonDocument.Parse(System.IO.File.ReadAllText(Session)).RootElement;

    static JsonElement Status(string mod) => Status().GetProperty("mods").EnumerateArray().Single(item => item.GetProperty("id").GetString() == mod);

    public static void WrongPlanIsRefused()
    {
        Expect.Equal(2u, Start("{}"));
        Expect.Contains("The plan is not valid", Log("runtime"));
    }

    public static void OtherBuildsAreRefused()
    {
        var bindings = typeof(Player).Assembly;
        var hashes = BuildCheck.HashGame(Environment.ProcessPath!, TestFiles.Metadata).Result;
        Expect.Equal(null, BuildCheck.Problem(bindings, hashes));
        Expect.Contains("made for another version of the game", BuildCheck.Problem(bindings, hashes with { Metadata = "" })!);
    }

    public static void WithoutFairPlayNoModIsLoaded()
    {
        // Without the runtime the game does all of it, so the checks below mean something.
        Expect.True(FakeGame.Boot(), "crash reports are on");
        FakeGame.PlaySong();
        Expect.Equal((1, 3, 1), (FakeGame.Uploads, FakeGame.AchievementSteps, FakeGame.Statistics));
        Expect.True(FakeGame.SpawnPlayers(uploads: false), "the lists stay");
        Expect.Equal((1, 200), (FakeGame.Matchmake(), FakeGame.QuickJoin()));

        FakeGame.Unhookable = System.Runtime.InteropServices.Marshal.ReadIntPtr(FakeGame.StreamMethod.Handle);
        string metadata = System.IO.File.ReadAllText(TestFiles.Metadata);
        System.IO.File.WriteAllText(TestFiles.Metadata, "another build");
        Expect.Equal(0u, Start(Plan()));
        FakeGame.RunFrame();
        FakeGame.RunFrame();
        Expect.Equal("failed", Status().GetProperty("state").GetString());
        Expect.Equal("", Log("menu"));

        System.IO.File.WriteAllText(TestFiles.Metadata, metadata);
        Expect.Equal(0u, Start(Plan()));
        FakeGame.Unhookable = 0;
        FakeGame.RunFrame();
        FakeGame.RunFrame();
        Expect.Equal("failed", Status().GetProperty("state").GetString());
        Expect.Equal("waiting", Status("test.alpha").GetProperty("state").GetString());
        Expect.Equal(0, Mods.Loaded.Count);
        Expect.Contains("Patchbay cannot keep modded scores off the leaderboards", Log("runtime"));
        Expect.Contains("too short to hook", Status().GetProperty("errors")[0].GetProperty("text").GetString()!);
        // The menus of the game still work, so they say it too. In the session before, nothing was sure to work.
        Expect.Contains("Your mods are off: Patchbay cannot keep modded scores off the leaderboards", Log("menu"));
    }

    public static void WholeSession()
    {
        PartyMods.NewPresence = static () => Kim;
        Expect.Equal(0u, Start(Plan()));
        FakeGame.Uploads = FakeGame.AchievementSteps = FakeGame.Statistics = 0;
        Expect.True(!FakeGame.Boot(), "crash reports are off");
        Expect.Equal(0, FakeGame.PlaySong());
        Expect.Equal((0, 0, 0), (FakeGame.Uploads, FakeGame.AchievementSteps, FakeGame.Statistics));
        Expect.True(!FakeGame.SpawnPlayers(uploads: false), "a friend who comes back is not looked up in lists nobody fills");
        Expect.True(FakeGame.SpawnPlayers(uploads: true), "lists that are in use stay");
        Expect.Equal((0, 403), (FakeGame.Matchmake(), FakeGame.QuickJoin()));
        FakeGame.OpenSearchPage();
        int failures = FakeGame.SearchFailures;
        Expect.True(failures > 0, "the page says that the search failed");
        FakeGame.OpenSearchPage();
        Expect.Equal(failures, FakeGame.SearchFailures);

        Expect.Equal("starting", Status().GetProperty("state").GetString());
        Expect.Equal("", Log("test.alpha"));

        FakeGame.RunFrame();
        Expect.Equal("running", Status().GetProperty("state").GetString());
        Expect.Equal("loaded", Status("test.alpha").GetProperty("state").GetString());
        Expect.Equal("loaded", Status("test.beta").GetProperty("state").GetString());
        Expect.Equal("loaded", Status("test.songs").GetProperty("state").GetString());
        Expect.Sequence(["test.alpha", "test.beta", "test.songs"], Mods.Loaded.Select(mod => mod.Id));
        // Without its list a mod works, but nobody knows what it does.
        Expect.Sequence(["This is test.alpha.", "This is test.beta.", ""], Mods.Loaded.Select(mod => mod.Description));
        Expect.Contains("The list of files of Songs cannot be read", Log("runtime"));

        string broken = Status("test.broken").GetProperty("problem").GetString()!;
        Expect.Contains("The patch Patches.Typo cannot be used: Player has no method \"Finnish\".", broken);
        Expect.Contains("The patch Patches.Wrong cannot be used", broken);
        Expect.Equal("It needs test.broken, which could not be loaded.", Status("test.needs").GetProperty("problem").GetString());
        Expect.Contains("test.broken", Status().GetProperty("errors")[0].GetProperty("source").GetString()!);

        Expect.Sequence(
            ["Alpha Running", "Beta Running", "Broken Failed", "Songs Failed", "Fails Failed", "Songs Running", "Gamma Off"],
            ModCatalog.All.Select(mod => $"{mod.Info.Name} {mod.State}"));
        Expect.Sequence(["test.beta", "test.gamma"], ModCatalog.All.Where(mod => mod.IsLobby).Select(mod => mod.Info.Id));
        // The menu starts when all mods are there, and everything below works although it fails.
        Expect.Contains("7 mods", Log("menu"));
        Expect.Contains("The Mods menu cannot be shown: System.InvalidOperationException: The menu does not fit.", Log("runtime"));

        // It started, with its own copy of Alpha.dll, and everything it had set up is gone again.
        Expect.Contains("no luck today", Status("test.fails").GetProperty("problem").GetString()!);
        Expect.Contains("library says hello Fails in test.fails", Log("test.fails"));

        // Alpha doubles the score, Beta logs it through Alpha's own class.
        var ada = new Player("Ada");
        Expect.Equal(10, ada.Score(5) * 2);
        ada.Finish(21);
        Expect.Equal(42, ada.score);
        Expect.Contains("Debug [test.alpha] loading with speed 1.5", Log("test.alpha"));
        Expect.Contains("Info [test.beta] Alpha says: hello Beta", Log("test.beta"));
        Expect.Contains("Info [test.beta] finished with 42", Log("test.beta"));

        FakeGame.RunFrame();
        FakeGame.RunFrame();
        FakeGame.LoadScene(12, 1);
        FakeGame.RunFrame();
        string alpha = Log("test.alpha");
        Expect.Contains("coroutine after 0.5", alpha);
        Expect.Contains("late 0.25", alpha);
        Expect.Contains("scene Scene 12 12 True", alpha);
        Expect.Contains("back on the main thread: True", WaitFor("test.alpha", "back on"));
        Expect.Contains("Beta's update", Log("test.beta"));
        Expect.Contains("speed = 2.0", System.IO.File.ReadAllText(Path.Combine(Data, "test.alpha", "settings.toml")));

        Expect.True(!Log("test.fails").Contains("still"), "nothing of a failed mod runs");
        LobbyModsRestWithoutTheOthers(ada);
        ModsComeWhileTheGameRuns(ada);
        AGuestGetsTheModsOfTheHost();
        FakeGame.Quit();
        Expect.Equal("closed", Status().GetProperty("state").GetString());
        string end = string.Join('\n', FakeIl2Cpp.Log.Where(line => line.Contains("quit") || line.Contains("unload")));
        Expect.Equal("Info [test.gamma] unload\nInfo [test.beta] unload\nInfo [test.alpha] quit\nInfo [test.alpha] unload", end);
        int lines = Log("test.alpha").Length;
        FakeGame.RunFrame();
        FakeGame.PlaySong();
        Expect.Equal(0, FakeGame.Uploads);
        ada.Finish(3);
        Expect.Equal(3, ada.score);
        Expect.Equal(lines, Log("test.alpha").Length);
    }

    /// <summary>Beta is a lobby mod, and Kim has no Patchbay.</summary>
    static void LobbyModsRestWithoutTheOthers(Player ada)
    {
        string Finish(int score)
        {
            int before = Log("test.beta").Length;
            ada.Finish(score);
            Expect.Equal(score * 2, ada.score);
            return Log("test.beta")[before..].TrimStart('\n');
        }
        static void Seconds(int count)
        {
            for (int i = 0; i < count * 4; i++) FakeGame.RunFrame();
        }

        Expect.True(PartyPlayers.IsKnown && PartyPlayers.Current.Count == 0, "nobody is in a party");
        int changes = 0;
        PartyPlayers.Changed.Add(() => changes++);
        FakeGame.BeginToJoinParty("Me", "Kim");
        Seconds(2);
        Expect.Sequence([("Me", true), ("Kim", false)], PartyPlayers.Current.Select(player => (player.Name, player.IsYou)));
        Expect.Equal(1, changes);
        Expect.True(Mods.IsActive("test.beta"), "the game does not know everybody yet");
        const string Hostile = "\\u003Cb\\u003E<b>Ki\u202Em\uD83C</b>\u2028\n";
        FakeGame.JoinParty("Me", Hostile);
        Seconds(2);
        Expect.True(Mods.IsLoaded("test.beta") && !Mods.IsActive("test.beta") && !Mods.IsActive("test.songs"), "Beta rests, and so does what needs it");
        Expect.True(Mods.IsActive("test.alpha"), "the library it needs stays active for others");
        Expect.Contains("off False", Log("test.beta"));
        Expect.Equal("", Finish(4));
        Expect.Equal(0, PartyStatus.Problems.Count);
        // What the mod still waits for has happened long ago, on this thread and on others.
        Thread.Sleep(50);
        Seconds(12);
        Expect.True(!Log("test.beta").Contains("after"), "a resting mod does not go on");
        var settings = ModCatalog.All.First(mod => mod.Info.Id == "test.beta").Host!.Settings;
        var speed = (Setting<float>)settings.All.Single();
        (speed.Value, speed.Value) = (2, 3);
        Expect.True(!Log("test.beta").Contains("speed"), "a resting mod is not told");
        const string Reason = "is off: Patchbay cannot see the mods of u003Cbu003EbKim\uFFFD/b";
        Expect.Sequence([$"Beta {Reason}", $"Songs {Reason}"], PartyStatus.Problems.Select(problem => problem.Text));
        Expect.Contains("Beta is off in this party: the mods of somebody cannot be seen", Log("party"));
        Expect.True(!Log("party").Contains("Kim"), "logs do not name friends");
        var beta = ModCatalog.All.Single(mod => mod.Info.Id == "test.beta");
        Expect.Equal("Version 1.0.0 - off in this party", ModsText.Subtitle(beta));
        Expect.Equal($"Everyone in the party needs it. Beta {Reason}.", ModsText.Details(beta));

        FakeGame.JoinParty("Me");
        Seconds(2);
        Expect.True(Mods.IsActive("test.beta"), "alone in a party");
        string back = Log("test.beta")[Log("test.beta").IndexOf("off False", StringComparison.Ordinal)..];
        Expect.Equal(1, back.Split("speed is").Length - 1);
        Expect.True(back.IndexOf("speed is 3, on True", StringComparison.Ordinal) is > 0 and var told && told < back.IndexOf("] on True", StringComparison.Ordinal), "the new value comes first");
        foreach (string what in (string[])["a frame", "a pause", "a thread"]) Expect.Equal(1, back.Split($"after {what}, on True").Length - 1);
        Expect.Equal(0, PartyStatus.Problems.Count);

        FakeGame.StartSong();
        FakeGame.JoinParty("Me", "Kim");
        Seconds(6);
        Expect.Contains("finished with 10", Finish(5));
        // The next song without the menu in between, in the same frame.
        FakeGame.StartSong();
        Expect.Equal("", Finish(6));
        FakeGame.OpenMenu();
        FakeGame.JoinParty();
        Seconds(2);
        Expect.Contains("finished with 14", Finish(7));
    }

    /// <summary>What the launcher answers next, or null if it crashes.</summary>
    static void Prepare(object? answer)
    {
        string file = Path.Combine(Directory.CreateDirectory(Path.Combine(Home, "launch")).FullName, "prepared.json");
        if (answer is null) System.IO.File.Delete(file);
        else System.IO.File.WriteAllText(file, JsonSerializer.Serialize(answer));
    }

    static object Answer(string? problem = null, object[]? offers = null, string[]? also = null, object? now = null, bool agreed = false) =>
        new { format = 1, id = "the id", problem, offers = offers ?? [], also = also ?? [], download_size = 2_500_000, agreed, now };

    static object Now(object[] mods, params object[] off) => new { framework = Array.Empty<string>(), mods, off };

    static T Finish<T>(Task<T> task)
    {
        for (int i = 0; i < 1000 && !task.IsCompleted; i++)
        {
            Thread.Sleep(10);
            FakeGame.RunFrame();
        }
        Expect.True(task.IsCompleted, "the launcher has answered");
        return task.Result;
    }

    static string Asked() => JsonDocument.Parse(System.IO.File.ReadAllText(Path.Combine(Home, "launch", "default.request.json"))).RootElement.GetProperty("ask").GetRawText();

    static ModState State(string mod) => ModCatalog.All.Single(report => report.Info.Id == mod).State;

    /// <summary>Gamma is another copy of Beta that was off at the start.</summary>
    static void ModsComeWhileTheGameRuns(Player ada)
    {
        // The player says yes in the window of the launcher.
        static Task<ModChange> Suggest(string id) => Wishes.Suggest!(id, "Beta", "");
        int changes = 0;
        ModCatalog.Changed += () => changes++;
        Prepare(null);
        Expect.Contains("The log says why", Finish(Suggest("test.gamma")).Problem!);
        Expect.Contains("The launcher gave no answer", Log("runtime"));
        Prepare(Answer("Gamma is broken."));
        Expect.Equal(new ModChange("Gamma is broken."), Finish(Suggest("test.gamma")));
        Expect.Equal((0, ModState.Off), (changes, State("test.gamma")));

        Prepare(Answer(now: Now([.. PlannedMods, Mod("test.gamma", "Beta", "test.alpha")])));
        var change = Suggest("test.gamma");
        Expect.Contains("busy", Finish(Suggest("test.alpha")).Problem!);
        Expect.Equal(new ModChange(null), Finish(change));
        Expect.Equal("""{"kind":"suggest","mod":"test.gamma","by":"Beta","reason":""}""", Asked());
        Expect.Equal((1, ModState.Running), (changes, State("test.gamma")));
        // The file is written once per second.
        Thread.Sleep(1100);
        FakeGame.RunFrame();
        Expect.Equal("loaded", Status("test.gamma").GetProperty("state").GetString());
        Expect.Contains("Alpha says: hello Beta", Log("test.gamma"));
        ada.Finish(8);
        Expect.Contains("finished with 16", Log("test.gamma"));

        // Songs is off now because Beta is. The code stays, but nothing of it runs.
        Prepare(Answer(also: ["Songs is switched off too."], now: Now([PlannedMods[0], Mod("test.gamma", "Beta", "test.alpha")], Off("test.beta"), Off("test.songs"))));
        Expect.Equal("Songs is switched off too.", Finish(Suggest("test.gamma")).Note);
        Expect.Equal((ModState.Off, ModState.Off, ModState.Running), (State("test.beta"), State("test.songs"), State("test.gamma")));
        Expect.True(!Mods.IsActive("test.beta") && Mods.IsActive("test.alpha"), "only Beta rests");
        int before = Log("test.beta").Length;
        ada.Finish(9);
        Expect.Equal(before, Log("test.beta").Length);

        // Another version of Beta has to wait, and a file that has changed is not loaded at all.
        var other = JsonSerializer.SerializeToNode(PlannedMods[1])!;
        other["version"] = "1.1.0";
        var changed = JsonSerializer.SerializeToNode(Mod("test.delta", "Alpha"))!;
        changed["code"]!["main"]!["sha256"] = new string('0', 64);
        Prepare(Answer(now: Now([PlannedMods[0], other, changed], Off("test.gamma"))));
        change = Suggest("test.beta");
        FakeGame.StartSong();
        for (int i = 0; i < 100; i++)
        {
            Thread.Sleep(10);
            FakeGame.RunFrame();
        }
        Expect.True(!change.IsCompleted && !Mods.IsActive("test.beta"), "nothing changes during a song");
        FakeGame.OpenMenu();
        Expect.Equal("Beta: 1.1.0 comes with the next start of the game.", Finish(change).Note);
        Expect.Equal("1.1.0 comes with the next start of the game.", ModCatalog.All.Single(mod => mod.Info.Id == "test.beta").AfterRestart);
        Expect.Equal((ModState.Running, ModState.Failed, ModState.Off), (State("test.beta"), State("test.delta"), State("test.gamma")));
        Expect.True(!Mods.IsActive("test.gamma") && Log("test.gamma").Contains("off False"), "Gamma rests");
        Expect.Contains("Its files have changed", ModCatalog.All.Single(mod => mod.Info.Id == "test.delta").Problem!);

        // A mod may ask for another one. Nothing changes if the player says no.
        int seen = changes;
        Prepare(Answer());
        Expect.Equal(ModChange.No, Finish(Wishes.Suggest!("test.extra", "Beta", "It is good")));
        Expect.Equal("""{"kind":"suggest","mod":"test.extra","by":"Beta","reason":"It is good"}""", Asked());
        Prepare(Answer("Nobody knows it."));
        Expect.Equal(new ModChange("Nobody knows it."), Finish(Suggest("test.extra")));
        Expect.Equal(seen, changes);
        Prepare(Answer());
        Expect.Equal(false, Finish(Wishes.Open!("https://example.com/", "Beta", "")));
        Expect.Equal("""{"kind":"open","address":"https://example.com/","by":"Beta","reason":""}""", Asked());
        Prepare(Answer(agreed: true));
        Expect.Equal(true, Finish(Wishes.Open("https://example.com/", "Beta", "")));

        // The player has heard about Beta.
        Prepare(Answer(now: Now([PlannedMods[0], other, changed], Off("test.gamma"))));
        Expect.Equal("", Finish(Suggest("test.alpha")).Note);
    }

    /// <summary>What a Steam friend writes.</summary>
    sealed class Friend : IPresence
    {
        readonly Dictionary<string, string> texts = [];

        /// <param name="mods">With their builds.</param>
        public void Has(params string[] mods)
        {
            Span<Guid> room = stackalloc Guid[2];
            MemoryMarshal.AsBytes(room[..1]).Fill(7);
            // The second one of the party.
            MemoryMarshal.AsBytes(room[1..])[0] = 2;
            new PartyRecord(PartyRecord.Tag(MemoryMarshal.AsBytes(room)), "00000001", false, "", mods, [], null, null).Write(new Pen(texts));
        }

        sealed class Pen(Dictionary<string, string> texts) : IPresence
        {
            public int FriendCount => 0;
            public uint Time => 0;
            public ulong Friend(int index) => 0;
            public string Read(ulong friend, string key) => "";
            public void Write(string key, string value) => texts[key] = value;
        }

        public int FriendCount => 1;
        public uint Time => 1_000_000;
        ulong IPresence.Friend(int index) => 2;
        public string Read(ulong friend, string key) => texts.GetValueOrDefault(key, "");
        public void Write(string key, string value) { }
    }

    static readonly Friend Kim = new();

    /// <summary>Kim is the host and has mods this player lacks.</summary>
    static void AGuestGetsTheModsOfTheHost()
    {
        static void Seconds(int count)
        {
            for (int i = 0; i < count * 4; i++) FakeGame.RunFrame();
        }
        static PartyOffer? Offered()
        {
            for (int i = 0; i < 300 && PartyOffers.Current is null; i++)
            {
                Thread.Sleep(10);
                FakeGame.RunFrame();
            }
            return PartyOffers.Current;
        }

        FakeGame.Host = 1;
        Kim.Has("test.gamma@1.0.0#00000001", "test.extra@2.0.0#00000002", "test.delta@1.0.0#00000003");
        Prepare(Answer(offers:
        [
            new { id = "test.gamma", version = "1.0.0", name = "Gamma", state = "off", reason = (string?)null, warnings = Array.Empty<string>() },
            new { id = "test.extra", version = "2.0.0", name = "Extra", state = "store", reason = (string?)null, warnings = new[] { "Uses the internet." } },
            new { id = "test.delta", version = "1.0.0", name = "Delta", state = "here", reason = (string?)null, warnings = Array.Empty<string>() },
        ]));
        FakeGame.JoinParty("Me", "Kim");
        Seconds(1);
        Expect.Equal(null, PartyOffers.Current);
        var offer = Offered()!;
        Expect.Equal("""{"kind":"look","mods":{"test.gamma":"1.0.0","test.extra":"2.0.0","test.delta":"1.0.0"}}""", Asked());
        Expect.Equal(("Kim", 2_500_000L, null), (offer.Host, offer.DownloadSize, offer.Problem));
        Expect.Sequence(["Gamma Off ", "Extra Store ", "Delta Refused It could not be loaded. The Mods page says why."], offer.Mods.Select(mod => $"{mod.Name} {mod.State} {mod.Reason}"));

        // Both are there now, but Extra is not the one Kim has.
        Prepare(Answer(now: Now([.. PlannedMods[..2], Mod("test.gamma", "Beta", "test.alpha"), Mod("test.extra", null)])));
        Expect.Equal("Kim has another build of Gamma, Extra than you. Ask them for the file.", Finish(PartyOffers.Install!()).Problem);
        Expect.Contains("\"get\"", Asked());
        Expect.True(Mods.IsLoaded("test.extra") && Mods.IsActive("test.extra"), "it is installed anyway");
        Expect.True(!Mods.IsActive("test.gamma"), "a lobby mod does not run before the party has agreed");
        Seconds(5);
        Expect.Equal(null, PartyOffers.Current);

        // Nobody is asked twice, only about something new. This time the launcher does not work.
        Prepare(null);
        Kim.Has("test.gamma@1.0.0#00000001", "test.more@1.0.0#00000004");
        offer = Offered()!;
        Expect.Contains("could not look", offer.Problem!);
        Expect.Sequence(["test.gamma Local", "test.more Local"], offer.Mods.Select(mod => $"{mod.Name} {mod.State}"));
        FakeGame.JoinParty();
        Seconds(1);
        Expect.Equal(null, PartyOffers.Current);
        Expect.Contains("The party has changed", Finish(PartyOffers.Install()).Problem!);
        FakeGame.Host = 0;
    }

    /// <summary>Runs frames until a background task has done its part.</summary>
    static string WaitFor(string mod, string text)
    {
        for (int i = 0; i < 100 && !Log(mod).Contains(text); i++)
        {
            Thread.Sleep(20);
            FakeGame.RunFrame();
        }
        return Log(mod);
    }
}
