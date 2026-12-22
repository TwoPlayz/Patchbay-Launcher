using Patchbay.Internal;

namespace Patchbay.Tests;

/// <summary>Events that all mods share, such as those of Patchbay.Game.</summary>
internal static class SharedEventTests
{
    static readonly Action<Action<int>, int> Call = static (handler, value) => handler(value);

    static void Listen(this HandlerList<Action<int>> list, ModLog mod, Action<int> handler) => ModScope.Run(mod, "Listening", () => list.Add(handler));

    public static void HandlersBelongToTheirMod()
    {
        using var capture = new LogCapture();
        var other = new ModLog("test.other");
        var list = new HandlerList<Action<int>>("Test.Event");
        var seen = new List<string>();
        Expect.True(!list.IsUsed, "nobody listens yet");
        list.Listen(capture.Log, value => seen.Add($"a{value}"));
        list.Listen(other, value => seen.Add($"b{value} {ModScope.Current == other}"));
        list.Raise(1, Call);

        capture.Log.IsSuspended = true;
        list.Raise(2, Call);
        list.Raise(3, Call, evenAtRest: true);
        capture.Log.IsSuspended = false;

        SharedHandlers.Remove(other);
        list.Raise(4, Call);
        SharedHandlers.Remove(capture.Log);
        Expect.True(!list.IsUsed, "all are gone");
        Expect.Sequence(["a1", "b1 True", "b2 True", "a3", "b3 True", "a4"], seen);
        Expect.Equal("", capture.Text);
    }

    public static void HandlersThatAlwaysFailAreRemoved()
    {
        using var capture = new LogCapture();
        var list = new HandlerList<Action<int>>("Test.Event");
        int good = 0;
        list.Listen(capture.Log, _ => throw new InvalidOperationException("no"));
        list.Listen(capture.Log, _ => good++);
        for (int i = 0; i < 15; i++) list.Raise(i, Call);
        Expect.Equal(15, good);
        Expect.Equal(11, capture.Lines.Count);
        Expect.Contains("Error [test.mod] A handler of Test.Event failed: System.InvalidOperationException: no", capture.Lines[0]);
        Expect.Equal("Error [test.mod] The handler of Test.Event failed 10 times and will not be called again.", capture.Lines[10]);
    }

    public static void OnceMeansOnceForEveryHandler()
    {
        using var capture = new LogCapture();
        var other = new ModLog("test.other");
        var list = new HandlerList<Action<int>>("Test.Event");
        var seen = new List<string>();
        list.Listen(capture.Log, value => seen.Add($"a{value}"));
        list.Listen(other, value => seen.Add($"b{value}"));
        other.IsSuspended = true;
        list.RaiseOnce(1, Call);
        list.RaiseOnce(2, Call);
        other.IsSuspended = false;
        list.RaiseOnce(3, Call);
        list.RaiseOnce(4, Call);
        Expect.Sequence(["a1", "b3"], seen);
    }
}

/// <summary>Parts of Patchbay.Game go off alone when the game no longer has what they need.</summary>
internal static class GameGroupTests
{
    /// <summary>Lets every group start as if it fitted, until it is disposed.</summary>
    sealed class Linked : IDisposable
    {
        readonly Func<IEnumerable<Type>, ModLog, List<string>, Action> before = GameLink.Bind;
        public int Installed;

        public Linked() => GameLink.Bind = (_, _, _) => () => Installed++;

        public void Dispose() => GameLink.Bind = before;
    }

    static class Part;

    public static void WhatIsMissingIsSaidOnce()
    {
        using var capture = new LogCapture();
        using var link = new Linked();
        var missing = new GameGroup("Test.Notes", static () => throw new TypeLoadException("Notes are gone."));
        var needsIt = new GameGroup("Test.Hits", static () => [typeof(Part)], needs: missing);
        var good = new GameGroup("Test.Menu", static () => [typeof(Part)]);
        var list = new HandlerList<Action>("Test.Hits.Hit");
        needsIt.Listen(list, static () => { });
        Expect.True(!missing.IsAvailable && !needsIt.IsAvailable && good.IsAvailable, "only one is off, with what needs it");
        Expect.Equal(1, link.Installed);
        Expect.Equal("Warn [game] Test.Notes cannot be used in this version of the game: Notes are gone.", capture.Text);
    }

    public static void PatchesThatDoNotFitSwitchOff()
    {
        using var capture = new LogCapture();
        using var link = new Linked();
        int installed = 0;
        GameLink.Bind = (_, _, problems) =>
        {
            problems.Add("The patch X cannot be used.");
            return () => installed++;
        };
        Expect.True(!new GameGroup("Test.UI", static () => [typeof(Part)]).IsAvailable, "it is off");
        Expect.Equal(0, installed);
        Expect.Contains("Test.UI cannot be used in this version of the game: The patch X cannot be used.", capture.Text);
    }

    enum Scene { Menu = 1, Song = 2 }

    public static void EnumsWithOtherNumbersSwitchOff()
    {
        using var capture = new LogCapture();
        using var link = new Linked();
        Expect.True(new GameGroup("Test.Menu", static () => [typeof(Part)], numbers: static () => [(Scene.Menu, "Menu"), (Scene.Song, "Song")]).IsAvailable, "all as before");
        // What the code was built with is no longer what the game has: moved, and gone.
        Expect.True(!new GameGroup("Test.Songs", static () => [typeof(Part)], numbers: static () => [((Scene)1, "Song"), (Scene.Menu, "Lobby")]).IsAvailable, "it is off");
        Expect.Equal(1, link.Installed);
        Expect.Equal("Warn [game] Test.Songs cannot be used in this version of the game: Scene.Song has changed. Scene.Lobby has changed.", capture.Text);
    }

    public static void AlwaysFailingFramesStop()
    {
        using var capture = new LogCapture();
        using var link = new Linked();
        int frames = 0;
        var group = new GameGroup("Test.Score", static () => [typeof(Part)], () =>
        {
            // One good frame in between starts the count again.
            if (++frames != 5) throw new InvalidOperationException("no score");
        });
        Expect.True(group.IsAvailable, "it starts");
        for (int i = 0; i < 30; i++) GameLink.RaiseFrame();
        Expect.Equal(15, frames);
        Expect.True(!group.IsAvailable, "it is off");
        Expect.Equal(3, capture.Lines.Count);
        Expect.Contains("Test.Score failed 10 times in a row", capture.Lines[2]);
    }
}

/// <summary>Toasts in a game that keeps them as STAGE TOUR does.</summary>
internal static class ToastTests
{
    sealed class Banner
    {
        public bool IsGone;
        /// <summary>How long the toast needs to come in, how long it stays, and how long the next one has to wait.</summary>
        public int Coming, Showing, Pause;
    }

    sealed class Game : IBanners<Banner>
    {
        const int Way = 2, Duration = 3, Delay = 2;

        public readonly ToastQueue<Banner> Toasts;
        /// <summary>Every start of a toast, with the scene.</summary>
        public readonly List<string> Seen = [];
        /// <summary>Static in the game, so it outlives the scene.</summary>
        readonly Queue<string> list = [];
        Banner? banner;
        string scene = "";
        public bool IsLoading, IsInSong;

        public Game() => Toasts = new(this);

        public void Open(string name)
        {
            if (banner is not null) banner.IsGone = true;
            (scene, banner) = (name, new Banner());
        }

        public void Run(int frames)
        {
            for (int i = 0; i < frames; i++)
            {
                if (banner is { Coming: > 0 })
                {
                    if (--banner.Coming == 0) banner.Showing = Duration;
                }
                else if (banner is { Showing: > 0 } && --banner.Showing == 0)
                {
                    list.Dequeue();
                    banner.Pause = Delay;
                }
                else if (banner is { Pause: > 0 } && --banner.Pause == 0) GoOn(banner);
                Toasts.Frame(() => !IsLoading && !IsInSong);
            }
        }

        /// <summary>The game starts a toast only if no other is in the list.</summary>
        public void Queue(string text)
        {
            list.Enqueue(text);
            if (list.Count == 1) GoOn(banner!);
        }

        public int Count => list.Count;
        public void RemoveFirst() => list.Dequeue();
        public bool IsGone(Banner banner) => banner.IsGone;
        public bool HasArrived(Banner banner) => banner.Showing > 0;
        public Banner? Find() => banner;

        public void GoOn(Banner banner)
        {
            if (list.Count > 0)
            {
                Expect.Equal(0, banner.Coming + banner.Showing);
                banner.Coming = Way;
                Seen.Add($"{scene}: {list.Peek()}");
            }
            Toasts.Looked(banner);
        }

        public void Show(Banner banner, string title, string text) => Queue(title + text);
    }

    public static void AToastDoesNotComeAgainInTheNextScene()
    {
        var game = new Game();
        game.Open("results");
        game.Toasts.Add("Well played", "");
        game.Run(4);
        game.Open("menu");
        game.Run(10);
        game.Open("song");
        game.Run(10);
        Expect.Sequence(["results: Well played"], game.Seen);
        Expect.Equal(0, game.Count);
    }

    /// <summary>Such as an achievement at the end of a song: the scene ends before anybody can read it.</summary>
    public static void AToastNobodyHasSeenComesInTheNextScene()
    {
        var game = new Game();
        game.Open("song");
        game.IsInSong = true;
        game.Queue("achievement");
        game.Run(1);
        game.Open("results");
        game.IsInSong = false;
        game.Run(20);
        game.Open("menu");
        game.Run(20);
        Expect.Sequence(["song: achievement", "results: achievement"], game.Seen);
        Expect.Equal(0, game.Count);
    }

    public static void ToastsComeOneAfterTheOther()
    {
        var game = new Game();
        game.Open("menu");
        game.Toasts.Add("a", "");
        game.Toasts.Add("b", "");
        game.Run(2);
        game.Queue("game");
        game.Run(30);
        Expect.Sequence(["menu: a", "menu: game", "menu: b"], game.Seen);
    }

    public static void ToastsWaitUntilTheyCanBeSeen()
    {
        var game = new Game { IsLoading = true };
        game.Toasts.Add("a", "");
        game.Run(5);
        game.Open("song");
        game.IsInSong = true;
        game.Toasts.Add("b", "");
        game.Run(5);
        game.IsLoading = false;
        game.Run(20);
        Expect.Equal(0, game.Seen.Count);
        game.Open("results");
        game.IsInSong = false;
        game.Run(20);
        Expect.Sequence(["results: a", "results: b"], game.Seen);
    }

    /// <summary>The game alone would show neither these nor any later ones.</summary>
    public static void WhatTheGameStillHasComesInTheNextScene()
    {
        var game = new Game();
        game.Open("results");
        foreach (string text in new[] { "level", "pedal", "invitation" }) game.Queue(text);
        game.Run(4);
        game.Open("menu");
        game.IsLoading = true;
        game.Queue("friend");
        game.Run(5);
        Expect.Sequence(["results: level"], game.Seen);
        game.IsLoading = false;
        // The scene ends in the pause between two toasts, so the next one was not on the screen yet.
        game.Run(7);
        Expect.Sequence(["results: level", "menu: pedal"], game.Seen);
        Expect.Equal(2, game.Count);
        game.Open("menu again");
        game.Run(30);
        Expect.Sequence(["results: level", "menu: pedal", "menu again: invitation", "menu again: friend"], game.Seen);
    }
}

/// <summary>What the Mods menu says and does, without the game.</summary>
internal static class ModsMenuTests
{
    enum Look { Plain, Neon, Gold, OldTV, OldTvSet }

    static ModReport Report(string name, bool isLobby = false, string? problem = null) =>
        new(new ModInfo("test.menu", name, "1.2.0", $"{name} is great."), isLobby, null, problem);

    /// <summary>What the game's labels would show: they leave out this letter.</summary>
    static string Seen(string text) => text.Replace("\u2060", "");

    public static void TagsStayText()
    {
        string line = PlainText.Line("a\n<size=900>\\u003Cb>  \u202Eb\u0007\t", 40);
        Expect.True(!line.Contains("<s") && !line.Contains("\\u"), line);
        Expect.Equal("a <size=900>\\u003Cb> b", Seen(line));
        Expect.Equal("one\n\ntwo", PlainText.Block(" one\r\n\r\ntwo\n", 40));
        // Neither half a letter nor a tag that the cut would make.
        Expect.Equal("\U0001F3B8\U0001F3B8...", PlainText.Line("\U0001F3B8\U0001F3B8\U0001F3B8\U0001F3B8", 3));
        Expect.Equal("<<b>", Seen(PlainText.Line("<\u200B<b>", 10)));
        Expect.True(!PlainText.Line("<\u2060b>", 10).Contains("<b"), "a letter that is taken out does not make a tag");
    }

    public static void ModsAreDescribed()
    {
        var running = Report("Neon");
        var lobby = Report("<b>More Notes", isLobby: true);
        var failed = Report("Broken", problem: "It needs x.y, which could not be loaded.");
        Expect.Equal("Neon", ModsText.Entry(running));
        Expect.Equal("Version 1.2.0 - running", ModsText.Subtitle(running));
        Expect.Equal("Neon is great.", ModsText.Description(running));
        Expect.Equal("Only you need it.", ModsText.Details(running));
        Expect.Equal("Broken\n<size=60%><alpha=#A0>could not be loaded", ModsText.Entry(failed));
        Expect.Equal("Only you need it. It could not be loaded. It needs x.y, which could not be loaded.", ModsText.Details(failed));
        Expect.Equal("2 of 3 running", ModsText.Summary([running, lobby, failed]));
        Expect.Equal("Get some in Patchbay", ModsText.Summary([]));

        Mods.Suspended = ["test.menu"];
        Expect.Equal("<b>More Notes\n<size=60%><alpha=#A0>off in this party", Seen(ModsText.Entry(lobby)));
        Expect.True(!ModsText.Entry(lobby).Contains("<b>"), "the name of a mod is no tag");
        Expect.Equal("Everyone in the party needs it. It is off until Patchbay knows the mods of everyone in the party.", ModsText.Details(lobby));
        PartyStatus.Set([new PartyProblem("test.menu", "More Notes is off: <b>Kim does not have it", "")]);
        Expect.Equal("Everyone in the party needs it. More Notes is off: <b>Kim does not have it.", Seen(ModsText.Details(lobby)));
        PartyStatus.Set([]);
        Mods.Suspended = [];
    }

    public static void ModsCanBeOff()
    {
        var off = Report("Neon") with { IsOff = true, IsLoaded = false };
        Expect.Equal("Version 1.2.0 - off", ModsText.Subtitle(off));
        Expect.Equal("Only you need it. Turn it on in Patchbay to use it.", ModsText.Details(off));
        Expect.Equal("Only you need it. It came with Highway, Skins.", ModsText.Details(Report("Neon") with { NeededBy = ["Highway", "Skins"] }));
        Expect.Equal("Only you need it. It has an update.", ModsText.Details(Report("Neon") with { AfterRestart = "It has an update." }));
    }

    public static void FailuresGiveOneToast()
    {
        Expect.Equal(null, ModsText.Failures([Report("Neon")]));
        Expect.Equal("Broken could not be loaded", ModsText.Failures([Report("Neon"), Report("Broken", problem: "x")])!.Value.Title);
        Expect.Equal("2 mods could not be loaded", ModsText.Failures([Report("A", problem: "x"), Report("B", problem: "x")])!.Value.Title);
    }

    static ModSettings NewSettings(ModLog log) => new(Path.Combine(TestFiles.Run, "menu", Path.GetRandomFileName(), "settings.toml"), "Test", log);

    public static void SettingsAreChangedInSteps()
    {
        using var capture = new LogCapture();
        var settings = NewSettings(capture.Log);
        var on = settings.Bind("on", true, "Show the counter");
        var look = settings.Bind("look", Look.Neon);
        var speed = settings.Bind("speed", 1.5f, "Scroll speed", min: 0.5f, max: 3f);
        var free = settings.Bind("free", 7, "No limits");
        var name = settings.Bind("name", "<b>x", "Name");
        Expect.Sequence([SettingKind.Switch, SettingKind.Choice, SettingKind.Range, SettingKind.Free, SettingKind.Free], settings.All.Select(setting => setting.Kind));

        Expect.Equal("Show the counter", ModsText.Label(on));
        Expect.Equal(1.0, on.Get(isCounting: false));
        on.Set(0);
        Expect.True(!on.Value, "switched off");
        Expect.Sequence(["Plain", "Neon", "Gold", "OldTV", "Old tv set"], look.Choices.Select(ModsText.Choice));
        Expect.Equal(1.0, look.Get(isCounting: true));
        look.Set(4);
        Expect.Equal(Look.OldTvSet, look.Value);
        Expect.Equal((0.5, 3.0, 0.1, 1), speed.Scale);
        speed.Set(1.6000000238418579);
        Expect.Equal(1.6f, speed.Value);
        speed.Set(99);
        Expect.Equal(3f, speed.Value);
        free.Set(1);
        Expect.Equal(7, free.Value);
        Expect.Contains("No limits: 7\n", ModsText.Free(free));
        Expect.Contains("Name: <b>x\n", Seen(ModsText.Free(name)));
        Expect.Equal("", capture.Text);
    }

    public static void NumbersAreRound()
    {
        Expect.Equal((0.0, 3.0, 1.0, 0), NumberSteps.Scale(0, 3));
        Expect.Equal((1.0, 100.0, 5.0, 0), NumberSteps.Scale(1, 100));
        Expect.Equal((0.0, 1.0, 0.05, 2), NumberSteps.Scale(0.0, 1.0));
        Expect.Equal(0.0, NumberSteps.Scale(5, 5).Step);
        Expect.Equal<object>(0.15f, NumberSteps.Round(0.15000000596, 0f, 1f));
        Expect.Equal<object>(7, NumberSteps.Round(7, 1, 100));
        Expect.Equal<object>(long.MaxValue, NumberSteps.Round(long.MaxValue, 0L, long.MaxValue));
        // The limit has more digits than the steps.
        Expect.Equal<object>(0.123f, NumberSteps.Round(0.1, 0.123f, 1f));
    }
}
