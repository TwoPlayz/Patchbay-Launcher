using System.Collections;
using System.Diagnostics;
using System.Globalization;
using System.Text.Json;
using Patchbay.Internal;
using Patchbay.Runtime;

namespace Patchbay.Tests;

/// <summary>Collects what a mod writes to the log.</summary>
internal sealed class LogCapture : IDisposable
{
    readonly Action<ModLog.Level, string, string> before = ModLog.Write;
    public readonly List<string> Lines = [];
    public readonly ModLog Log = new("test.mod");

    public LogCapture() => ModLog.Write = (level, source, text) => Lines.Add($"{level} [{source}] {text}");

    public string Text => string.Join('\n', Lines);

    public void Dispose() => ModLog.Write = before;
}

internal static class SettingsTests
{
    public static void AModCannotFillTheDisk()
    {
        using var capture = new LogCapture();
        string path = Path.Combine(TestFiles.Run, "large.toml");
        var settings = new ModSettings(path, "Large", capture.Log);
        var text = settings.Bind("text", "small");
        settings.Save();
        text.Value = new string('a', 2_000_000);
        settings.Save();
        Expect.Contains("have more than", capture.Text);
        Expect.True(new FileInfo(path).Length < 1000, "the file of before is still there");

        long letters = 0;
        var write = ModLog.Write;
        ModLog.Write = (_, _, line) => letters += line.Length;
        try
        {
            var log = new ModLog("large");
            string line = new('b', 1_000_000);
            for (int i = 0; i < 3000; i++) log.Info(line);
            Expect.True(letters is > 7_000_000 and < 9_000_000, $"{letters} letters");
        }
        finally
        {
            ModLog.Write = write;
        }
    }

    enum Colour { Red, Blue }

    static string NewFile(string? content = null)
    {
        string path = Path.Combine(TestFiles.Run, "settings", Path.GetRandomFileName(), "settings.toml");
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        if (content is not null) File.WriteAllText(path, content);
        return path;
    }

    public static void ValuesSurviveARestart()
    {
        using var capture = new LogCapture();
        string path = NewFile();
        const string Awkward = "a \"quoted\" \\ text\nwith # and = in it, ü 🎸";
        // The computer's language must not change how numbers are written.
        var culture = CultureInfo.CurrentCulture;
        CultureInfo.CurrentCulture = new CultureInfo("") { NumberFormat = { NumberDecimalSeparator = "," } };
        var first = new ModSettings(path, "Test 1.0.0", capture.Log);
        first.Bind("speed", 1.5f, "Scroll speed", min: 0.5f, max: 3f).Value = 2.25f;
        first.Bind("name", "x").Value = Awkward;
        first.Bind("look.colour", Colour.Red).Value = Colour.Blue;
        first.Bind("on", true).Value = false;
        first.Bind("big", 1L).Value = long.MaxValue;
        first.Bind("exact", 0.1).Value = 1e300;
        first.Save();
        CultureInfo.CurrentCulture = culture;

        var second = new ModSettings(path, "Test 1.0.0", capture.Log);
        Expect.Equal(2.25f, second.Bind("speed", 1.5f, "Scroll speed", min: 0.5f, max: 3f).Value);
        Expect.Equal(Awkward, second.Bind("name", "x").Value);
        Expect.Equal(Colour.Blue, second.Bind("look.colour", Colour.Red).Value);
        Expect.Equal(false, second.Bind("on", true).Value);
        Expect.Equal(long.MaxValue, second.Bind("big", 1L).Value);
        Expect.Equal(1e300, second.Bind("exact", 0.1).Value);
        Expect.Equal("", capture.Text);
    }

    public static void ChangesAreLimitedAndAnnouncedOnce()
    {
        using var capture = new LogCapture();
        var settings = new ModSettings(NewFile(), "Test", capture.Log);
        var speed = settings.Bind("speed", 1.5f, "Scroll speed", min: 0.5f, max: 3f);
        var seen = new List<float>();
        speed.Changed += seen.Add;
        speed.Value = 10f;
        speed.Value = 3f;
        speed.Value = 0f;
        speed.Reset();
        Expect.Sequence([3f, 0.5f, 1.5f], seen);
        Expect.Equal<object?>(0.5f, speed.Min);
        float plain = speed;
        Expect.Equal(1.5f, plain);
    }

    public static void FileOfAPlayerIsRead()
    {
        using var capture = new LogCapture();
        var settings = new ModSettings(NewFile("""
            # comment
            speed = 9.5 # too fast
            count = 7
            colour = "blue"
            path = 'C:\songs'
            left = true

            [look]
            size = "a # is no comment here"
            """), "Test", capture.Log);
        Expect.Equal(3f, settings.Bind("speed", 1f, "", min: 0f, max: 3f).Value);
        Expect.Equal(7, settings.Bind("count", 1).Value);
        Expect.Equal(Colour.Blue, settings.Bind("colour", Colour.Red).Value);
        Expect.Equal(@"C:\songs", settings.Bind("path", "").Value);
        Expect.Equal("a # is no comment here", settings.Bind("look.size", "").Value);
        Expect.Equal(1, capture.Lines.Count);
        Expect.Contains("speed = 9.5 is not valid and was replaced by 3.0", capture.Text);
    }

    public static void ValuesNobodyAskedForAreKept()
    {
        using var capture = new LogCapture();
        string path = NewFile("old = 5\n[group]\nother = \"x\"\n");
        var settings = new ModSettings(path, "Test", capture.Log);
        settings.Bind("new", 1).Value = 2;
        settings.Save();
        var read = SettingsFile.Parse(File.ReadAllText(path));
        Expect.Sequence(["new=2", "old=5", "group.other=\"x\""], read.Select(pair => $"{pair.Key}={pair.Value}"));
    }

    public static void DamagedFileIsKeptAside()
    {
        using var capture = new LogCapture();
        string path = NewFile("speed = 1\nthis is nonsense\n");
        var settings = new ModSettings(path, "Test", capture.Log);
        Expect.Equal(4, settings.Bind("speed", 4).Value);
        Expect.Contains("Line 2 is not a setting", capture.Text);
        Expect.Contains("this is nonsense", File.ReadAllText(Path.ChangeExtension(path, ".broken.toml")));
    }

    public static void MistakesOfAuthorsAreExplained()
    {
        using var capture = new LogCapture();
        var settings = new ModSettings(NewFile(), "Test", capture.Log);
        settings.Bind("a", 1);
        Expect.Throws<ArgumentException>(() => settings.Bind("a", 1), "bound twice");
        Expect.Throws<ArgumentException>(() => settings.Bind("a b", 1), "cannot be the name of a setting");
        Expect.Throws<NotSupportedException>(() => settings.Bind("list", new List<int>()), "Use bool, a number, string or an enum");
        Expect.Throws<ArgumentException>(() => settings.Bind("range", 1, "", min: 5, max: 2), "larger than its largest");
    }
}

/// <summary>What a mod can do with its own files without an ability.</summary>
internal static class ModFilesTests
{
    sealed class FilesMod : Mod;

    static readonly string All = Path.Combine(TestFiles.Run, "files");

    /// <summary>A mod with <c>content/songs/tips.txt</c>, <c>README.md</c> beside <c>content</c>, and no data folder yet.</summary>
    static (Mod Mod, string Package, string Data) NewMod()
    {
        string folder = Path.Combine(All, Path.GetRandomFileName()), package = Path.Combine(folder, "package"), data = Path.Combine(folder, "data", "test.mod");
        Directory.CreateDirectory(Path.Combine(package, "content", "songs"));
        File.WriteAllText(Path.Combine(package, "content", "songs", "tips.txt"), "ü 🎸");
        File.WriteAllText(Path.Combine(package, "README.md"), "outside");
        return (new ModHost(new ModInfo("test.mod", "Test", "1.0.0"), package, data).Create(typeof(FilesMod)), package, data);
    }

    static IEnumerable<string> Files(string folder) =>
        Directory.EnumerateFiles(folder, "*", SearchOption.AllDirectories).Select(file => Path.GetRelativePath(folder, file)).Order(StringComparer.Ordinal);

    /// <summary>Everything a mod can do with a path.</summary>
    static Action[] Uses(Mod mod, string path) =>
    [
        () => mod.ReadContentText(path), () => mod.ReadContentBytes(path), () => mod.ReadDataText(path), () => mod.ReadDataBytes(path),
        () => mod.WriteDataText(path, "x"), () => mod.WriteDataBytes(path, [1]),
    ];

    /// <summary>A link to a folder that needs no rights, unlike the ones .NET can make.</summary>
    static void Link(string link, string target)
    {
        using var command = Process.Start(new ProcessStartInfo("cmd.exe", $"/d /c mklink /J \"{link}\" \"{target}\"") { RedirectStandardOutput = true })!;
        command.StandardOutput.ReadToEnd();
        command.WaitForExit();
        Expect.True(Directory.Exists(link), "the link was made");
    }

    public static void ContentIsRead()
    {
        var (mod, _, _) = NewMod();
        Expect.Equal("ü 🎸", mod.ReadContentText("songs/tips.txt"));
        Expect.Equal("ü 🎸", mod.ReadContentText(@"Songs\TIPS.txt"));
        Expect.Equal(7, mod.ReadContentBytes("songs/tips.txt").Length);
        Expect.Throws<FileNotFoundException>(() => mod.ReadContentText("tips.txt"), "There is no file \"content/tips.txt\" in Test 1.0.0.");
        Expect.Throws<FileNotFoundException>(() => mod.ReadContentBytes("songs"), "content/songs");
        Expect.Throws<FileNotFoundException>(() => mod.ReadContentText("README.md"), "content/README.md");
    }

    public static void DataIsWrittenAndRead()
    {
        var (mod, _, data) = NewMod();
        Expect.Equal(null, mod.ReadDataText("diary.txt"));
        Expect.Equal(null, mod.ReadDataBytes("no/such/folder.bin"));
        Expect.True(!Directory.Exists(data), "reading creates nothing");
        mod.WriteDataText("diary.txt", "a long first text");
        mod.WriteDataText("diary.txt", "short ü");
        Expect.Equal("short ü", mod.ReadDataText("diary.txt"));
        Expect.Equal(8, File.ReadAllBytes(Path.Combine(data, "diary.txt")).Length);
        mod.WriteDataBytes(@"songs\best/1.bin", [0, 255, 7]);
        Expect.Sequence<byte>([0, 255, 7], mod.ReadDataBytes("songs/best/1.bin")!);
        mod.WriteDataText("empty", "");
        Expect.Equal("", mod.ReadDataText("empty"));
        // Half of an emoji, as in a title that was cut off.
        mod.WriteDataText("half", "x\uD83C");
        Expect.Equal("x\uFFFD", mod.ReadDataText("half"));
        Expect.Sequence(["diary.txt", "empty", "half", @"songs\best\1.bin"], Files(data));
    }

    public static void AFailedWriteLeavesTheOldFile()
    {
        var (mod, _, data) = NewMod();
        mod.WriteDataText("diary.txt.new", "a file of its own");
        mod.WriteDataText("diary.txt", "old");
        // Who writes directly into the file is allowed to do so here, but not who replaces it.
        using (File.Open(Path.Combine(data, "diary.txt"), FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
        {
            Expect.Throws<IOException>(() => mod.WriteDataText("diary.txt", "new"), "Windows refused to open \"diary.txt\"");
            Expect.Equal("old", mod.ReadDataText("diary.txt"));
        }
        // The path has the name of the player in it, and mods can use the internet.
        using (File.Open(Path.Combine(data, "diary.txt"), FileMode.Open, FileAccess.Read, FileShare.None))
        {
            foreach (var use in (Action[])[() => mod.ReadDataText("diary.txt"), () => mod.WriteDataText("diary.txt", "new"), () => mod.WriteDataText("diary.txt/x", "new")])
                Expect.True(!Expect.Throws<IOException>(use).ToString().Contains(Path.GetFileName(TestFiles.Run) + "\\"), "the message has no path");
        }
        File.SetAttributes(Path.Combine(data, "diary.txt"), FileAttributes.ReadOnly);
        Expect.Throws<IOException>(() => mod.WriteDataBytes("diary.txt", [1]), "protected");
        Expect.Equal("old", mod.ReadDataText("diary.txt"));
        File.SetAttributes(Path.Combine(data, "diary.txt"), FileAttributes.Normal);
        mod.WriteDataText("diary.txt", "new");
        mod.WriteDataText("songs/best", "1");
        Expect.Throws<IOException>(() => mod.WriteDataText("songs", "x"));
        Expect.Equal("a file of its own", mod.ReadDataText("diary.txt.new"));
        Expect.Sequence(["diary.txt", "diary.txt.new", @"songs\best"], Files(data));
    }

    public static void OtherPathsAreRefused()
    {
        var (mod, _, data) = NewMod();
        (string Reason, string[] Paths)[] refused =
        [
            ("The path is empty", [""]),
            ("without a drive or a slash in front", ["/x", @"\x", "//server/share/x", @"\\server\share\x", @"\\?\C:\x", @"\\.\nul", @"\??\C:\x", @"C:\x", "c:/x", "C:x", "C:", "d:../x"]),
            ("leads out of the folder", ["..", "../x", @"..\x", "../../package/README.md", "songs/../../README.md", @"songs\..\x", "songs/.."]),
            ("has an empty part", [".", "./x", "songs/./x", "songs//x", "songs/", @"songs\\x"]),
            ("a hidden part of another file", ["x.txt:more", "x.txt::$DATA", "songs/x:more:$DATA", ":x"]),
            ("a character Windows does not allow", ["x?", "*.txt", "a|b", "a<b", "a>b", "\"x\"", "a\nb", "a\0b", "a\tb"]),
            ("ends with a space or a dot", ["x.", "x ", " x", "...", ".. ", ".. /x", "songs /x", "songs./x", "x.txt. ."]),
            ("the name of a device", ["nul", "NUL.txt", "con", "Aux.log", "prn", "songs/nul", "nul/x", "nul .txt", "nul.tar.gz", "com0", "COM1", "com9.txt", "COM¹", "lpt1", "LPT³.x", "conin$", "CONOUT$", "clock$"]),
        ];
        var before = Files(All).ToArray();
        foreach (var (reason, paths) in refused)
        {
            foreach (string path in paths)
            {
                foreach (var use in Uses(mod, path)) Expect.Throws<ArgumentException>(use, reason);
            }
        }
        Expect.Sequence(before, Files(All));
        Expect.True(!Directory.Exists(data), "nothing was created");

        string[] allowed = ["common.txt", "com", "com10", "com.txt", "console", "nulls.txt", "a..b", ".hidden", "a b.txt", "x~1.txt", "ü 🎸.txt"];
        foreach (string path in allowed)
        {
            mod.WriteDataText(path, path);
            Expect.Equal(path, mod.ReadDataText(path));
        }
        Expect.Sequence(allowed.Order(StringComparer.Ordinal), Files(data));
    }

    public static void LinksAreNotFollowed()
    {
        var (mod, package, data) = NewMod();
        string outside = Directory.CreateDirectory(Path.Combine(All, "outside")).FullName, content = Path.Combine(package, "content"), moved = Path.Combine(All, "moved");
        File.WriteAllText(Path.Combine(outside, "secret.txt"), "secret");
        Directory.CreateDirectory(Path.Combine(data, "songs"));
        string[] links = [Path.Combine(content, "link"), Path.Combine(content, "songs", "link"), Path.Combine(data, "link"), Path.Combine(data, "songs", "link"), moved];
        try
        {
            foreach (string link in links) Link(link, outside);
            foreach (string path in (string[])["link", "link/secret.txt", "LINK/new.txt", "songs/link/secret.txt", "link/deeper/new.txt"])
            {
                foreach (var use in Uses(mod, path)) Expect.Throws<ArgumentException>(use, "is a link, and links are not followed");
            }
            Expect.Sequence(["secret.txt"], Files(outside));
            Expect.Equal("secret", File.ReadAllText(Path.Combine(outside, "secret.txt")));

            // A player may keep all the data of a mod somewhere else.
            var other = new ModHost(new ModInfo("test.mod", "Test", "1.0.0"), package, moved).Create(typeof(FilesMod));
            Expect.Equal("secret", other.ReadDataText("secret.txt"));
        }
        finally
        {
            // The next run deletes this folder, and .NET fails if there are links in it.
            foreach (string link in links.Where(Directory.Exists)) Directory.Delete(link);
        }
    }

    public static void SettingsAreNotOverwritten()
    {
        var (mod, _, data) = NewMod();
        // A folder of this name would be as bad, and there is no file yet that would be in its way.
        foreach (string path in (string[])["settings.toml", "Settings.TOML", "settings.toml/x"])
        {
            Expect.Throws<ArgumentException>(() => mod.WriteDataText(path, "x"), "Change them with Settings.");
            Expect.Throws<ArgumentException>(() => mod.WriteDataBytes(path, [1]), "Change them with Settings.");
        }
        Expect.True(!Directory.Exists(data), "nothing was created");

        mod.Settings.Bind("speed", 1);
        mod.Settings.Save();
        string file = Path.Combine(data, "settings.toml"), settings = File.ReadAllText(file);
        // Windows may have a second, short name for the file, and other letters may count as the same ones.
        foreach (string path in (string[])["SETTIN~1.TOM", "settin~1.tom", "\u017Fettings.toml", "settings.toml"])
        {
            bool isSettings = File.Exists(Path.Combine(data, path));
            Action write = () => mod.WriteDataText(path, "x");
            if (isSettings) Expect.Throws<ArgumentException>(write, "Change them with Settings.");
            else
            {
                write();
                // On a drive without short names this is a file of its own. The next name must not find it.
                File.Delete(Path.Combine(data, path));
            }
        }
        Expect.Equal(settings, File.ReadAllText(file));
        Expect.Equal(settings, mod.ReadDataText("settings.toml"));
        mod.WriteDataText("settings.json", "{}");
        mod.WriteDataText("old/settings.toml", "x");
    }
}

internal static class CoroutineTests
{
    public static void WaitsAndNestedRoutines()
    {
        using var capture = new LogCapture();
        var scheduler = new CoroutineScheduler(capture.Log);
        var seen = new List<string>();
        bool open = false;
        IEnumerator Inner()
        {
            seen.Add("inner");
            yield return Wait.Frames(2);
            seen.Add("inner end");
        }
        IEnumerator Outer()
        {
            seen.Add("start");
            yield return null;
            seen.Add("frame");
            yield return Inner();
            seen.Add("outer");
            yield return Wait.Seconds(1f);
            seen.Add("second");
            yield return Wait.Until(() => open);
            seen.Add("open");
        }
        var routine = scheduler.Start(Outer());
        Expect.Sequence(["start"], seen);
        scheduler.Tick(0.4f);
        Expect.Sequence(["start", "frame", "inner"], seen);
        scheduler.Tick(0.4f);
        Expect.Equal(3, seen.Count);
        scheduler.Tick(0.4f);
        Expect.Sequence(["start", "frame", "inner", "inner end", "outer"], seen);
        scheduler.Tick(0.4f);
        scheduler.Tick(0.4f);
        Expect.Equal(5, seen.Count);
        scheduler.Tick(0.4f);
        Expect.Equal("second", seen[^1]);
        scheduler.Tick(0.4f);
        Expect.True(routine.IsRunning, "it still waits");
        open = true;
        scheduler.Tick(0.4f);
        Expect.Equal("open", seen[^1]);
        Expect.True(!routine.IsRunning, "it came to its end");
    }

    /// <summary>Waits for another coroutine and writes down when it goes on.</summary>
    static IEnumerator After(Func<Coroutine> other, string name, List<string> seen)
    {
        yield return other();
        seen.Add(name);
    }

    public static void OneWaitsForAnother()
    {
        using var capture = new LogCapture();
        var scheduler = new CoroutineScheduler(capture.Log);
        var seen = new List<string>();
        IEnumerator Work(int frames)
        {
            yield return Wait.Frames(frames);
            seen.Add($"worked {frames}");
        }
        IEnumerator Unity()
        {
            yield return null;
            seen.Add("start");
            yield return scheduler.Start(Work(2));
            seen.Add("next");
            yield return scheduler.Start(Work(1));
            seen.Add("end");
        }
        var routine = scheduler.Start(Unity());
        // Each of them waits for one that is behind it, but all go on in the same frame.
        Coroutine first = null!, second = null!;
        first = scheduler.Start(After(() => routine, "first", seen));
        second = scheduler.Start(After(() => first, "second", seen));
        scheduler.Tick(0);
        scheduler.Tick(0);
        Expect.Sequence(["start"], seen);
        scheduler.Tick(0);
        Expect.Sequence(["start", "worked 2", "next"], seen);
        scheduler.Tick(0);
        Expect.Sequence(["start", "worked 2", "next", "worked 1", "end", "first", "second"], seen);

        // One that is over already takes no time.
        scheduler.Start(After(() => routine, "late", seen));
        Expect.Equal("late", seen[^1]);
        Expect.Equal("", capture.Text);
    }

    public static void HoweverItEndsTheOthersGoOn()
    {
        using var capture = new LogCapture();
        var scheduler = new CoroutineScheduler(capture.Log);
        var seen = new List<string>();
        bool fails = false;
        IEnumerator Endless()
        {
            while (!fails) yield return null;
            throw new InvalidOperationException("oh no");
        }
        IEnumerator Cleaning(string name)
        {
            try
            {
                yield return Endless();
            }
            finally
            {
                seen.Add($"{name} cleans");
                if (name == "bad") throw new InvalidOperationException("cannot clean");
            }
        }
        var stopped = scheduler.Start(Cleaning("stopped"));
        scheduler.Start(After(() => stopped, "after stopped", seen));
        scheduler.Tick(0);
        Expect.Equal(0, seen.Count);
        stopped.Stop();
        scheduler.Tick(0);
        Expect.Sequence(["stopped cleans", "after stopped"], seen);

        seen.Clear();
        var bad = scheduler.Start(Cleaning("bad"));
        scheduler.Start(After(() => bad, "after bad", seen));
        // Who does not want to wait any longer does not stop the other one.
        var impatient = scheduler.Start(After(() => bad, "never", seen));
        impatient.Stop();
        scheduler.Tick(0);
        Expect.True(bad.IsRunning && !impatient.IsRunning, "only one was stopped");
        fails = true;
        scheduler.Tick(0);
        Expect.Sequence(["bad cleans", "after bad"], seen);
        Expect.Contains("oh no", capture.Text);
        Expect.Contains("cannot clean", capture.Text);
        Expect.True(!bad.IsRunning, "it is over although it could not clean up");
    }

    public static void NobodyWaitsForHimself()
    {
        using var capture = new LogCapture();
        var scheduler = new CoroutineScheduler(capture.Log);
        var seen = new List<string>();
        Coroutine self = null!, first = null!, second = null!, third = null!;
        IEnumerator Later(Func<Coroutine> other, string name)
        {
            yield return null;
            // Also from the inside of another routine.
            yield return After(other, name, seen);
        }
        self = scheduler.Start(Later(() => self, "self"));
        scheduler.Tick(0);
        Expect.True(!self.IsRunning, "it failed");
        Expect.Contains("A coroutine cannot wait for itself", capture.Lines.Single());

        first = scheduler.Start(Later(() => third, "first"));
        second = scheduler.Start(Later(() => first, "second"));
        third = scheduler.Start(Later(() => second, "third"));
        scheduler.Tick(0);
        // The last one would close the circle. It fails, so the others can go on.
        Expect.Sequence(["first", "second"], seen);
        Expect.Equal(2, capture.Lines.Count);
        Expect.True(!first.IsRunning && !second.IsRunning && !third.IsRunning, "all are over");
    }

    public static void AModMayWaitForAnotherMod()
    {
        using var capture = new LogCapture();
        CoroutineScheduler library = new(capture.Log), user = new(capture.Log);
        var seen = new List<string>();
        IEnumerator Work()
        {
            yield return null;
            seen.Add("worked");
            yield return Wait.Until(static () => false);
        }
        var work = library.Start(Work());
        user.Start(After(() => work, "user", seen));
        // The library is off, so its coroutines rest, and so does who waits for them.
        for (int i = 0; i < 3; i++) user.Tick(0);
        Expect.Equal(0, seen.Count);
        library.Tick(0);
        user.Tick(0);
        Expect.Sequence(["worked"], seen);
        library.StopAll();
        user.Tick(0);
        Expect.Sequence(["worked", "user"], seen);
        Expect.Equal("", capture.Text);
    }

    public static void WhatNobodyCanWaitForIsNamed()
    {
        using var capture = new LogCapture();
        static IEnumerator Wrong()
        {
            yield return "a second";
        }
        Expect.True(!new CoroutineScheduler(capture.Log).Start(Wrong()).IsRunning, "it failed");
        Expect.Contains("A coroutine cannot wait for a System.String. Return null, a Wait, another IEnumerator or a Coroutine.", capture.Text);
    }

    public static void WorkOfAnUnloadedModIsDropped()
    {
        using var capture = new LogCapture();
        var seen = new List<string>();
        void Later(string what) => ModScope.Run(capture.Log, "", () => MainThread.Enqueue(() => seen.Add(what)));
        capture.Log.IsSuspended = true;
        Later("first");
        MainThread.RunWaiting();
        Later("second");
        capture.Log.IsSuspended = false;
        MainThread.RunWaiting();
        Expect.Sequence(["first", "second"], seen);
        capture.Log.IsSuspended = true;
        Later("rests");
        MainThread.RunWaiting();
        Later("waits");
        MainThread.Enqueue(() => seen.Add("of another"));
        capture.Log.IsGone = true;
        MainThread.RunWaiting();
        Later("comes back from another thread");
        MainThread.RunWaiting();
        capture.Log.IsSuspended = false;
        MainThread.RunWaiting();
        Expect.Sequence(["first", "second", "of another"], seen);
    }

    public static void MuchWorkOfARestingModIsDoneQuickly()
    {
        using var capture = new LogCapture();
        const int Count = 200_000;
        int done = 0;
        capture.Log.IsSuspended = true;
        ModScope.Run(capture.Log, "", () =>
        {
            for (int i = 0; i < Count; i++) MainThread.Enqueue(() => done++);
        });
        MainThread.RunWaiting();
        capture.Log.IsSuspended = false;
        long start = Stopwatch.GetTimestamp();
        MainThread.RunWaiting();
        Expect.Equal(Count, done);
        // It takes a few hundredths of a second. If every item is searched for in the list, it takes many seconds.
        Expect.True(Stopwatch.GetElapsedTime(start).TotalSeconds < 2, "the game does not stand still");
    }

    public static void OneFailureDoesNotStopTheOthers()
    {
        using var capture = new LogCapture();
        var scheduler = new CoroutineScheduler(capture.Log);
        int steps = 0;
        bool cleaned = false;
        IEnumerator Bad()
        {
            try
            {
                yield return null;
                throw new InvalidOperationException("oh no");
            }
            finally
            {
                cleaned = true;
            }
        }
        IEnumerator Good()
        {
            while (true)
            {
                steps++;
                yield return null;
            }
        }
        scheduler.Start(Bad());
        var good = scheduler.Start(Good());
        scheduler.Tick(0);
        scheduler.Tick(0);
        Expect.Equal(3, steps);
        Expect.True(cleaned, "finally ran");
        Expect.Contains("oh no", capture.Text);
        scheduler.StopAll();
        scheduler.Tick(0);
        Expect.Equal(3, steps);
        Expect.True(!good.IsRunning, "StopAll stops it");
    }
}

internal static class PlanTests
{
    const string Valid = """
        {
          "format": 2,
          "instance": "default",
          "mode": {
            "kind": "play", "dotnet": "D", "framework": ["F/System.Runtime.dll"],
            "runtime": { "path": "R/Patchbay.Runtime.dll", "sha256": "00" },
            "shared": [{ "path": "S/StageTour.dll", "sha256": "01" }],
            "session": "session.json", "data": "data",
            "mods": [
              { "id": "a.b", "name": "B", "version": "1.0.0", "folder": "M",
                "code": { "main": { "path": "M/B.dll", "sha256": "02" }, "libraries": [] }, "uses": ["a.c"], "capabilities": ["network"], "party": ["a.c"], "needed_by": [], "hosts": ["example.com"] },
              { "id": "a.c", "name": "C", "version": "2.0.0", "folder": "N", "code": null, "uses": [], "capabilities": [], "party": [], "needed_by": ["B"], "hosts": [] }
            ],
            "off": [{ "id": "a.d", "name": "D", "version": "1.0.0", "folder": "O", "is_lobby": true }],
            "helper": { "program": "P/Patchbay.exe", "home": "H" }
          },
          "log": "session.log"
        }
        """;

    public static void PlanOfTheLauncherIsUnderstood()
    {
        var plan = Plan.Parse(Valid);
        Expect.Equal("default", plan.Instance);
        Expect.Equal("StageTour", plan.Mode.Shared[0].Name);
        Expect.Equal("M/B.dll", plan.Mode.Mods[0].Code!.Main.Path);
        Expect.Equal("a.c", plan.Mode.Mods[0].Uses[0]);
        Expect.True(plan.Mode.Mods[1].Code is null, "a mod without code");
        Expect.Sequence(["B"], plan.Mode.Mods[1].NeededBy);
        Expect.True(plan.Mode.Off.Single() is { Id: "a.d", IsLobby: true }, "a mod that is off");
        Expect.Equal(new Helper("P/Patchbay.exe", "H"), plan.Mode.Helper);
        Expect.Equal(null, Plan.Parse(Valid.Replace("{ \"program\": \"P/Patchbay.exe\", \"home\": \"H\" }", "null")).Mode.Helper);
    }

    /// <summary>The texts of crates/plan/src/request.rs.</summary>
    public static void TheLauncherIsAsked()
    {
        static string Text(Ask ask) => JsonSerializer.Serialize(new Request(1, "ab12", ask), Plan.Json);
        Expect.Equal("""{"format":1,"id":"ab12","ask":{"kind":"suggest","mod":"ann.skins","by":"Hits","reason":""}}""", Text(new Ask("suggest") { Mod = "ann.skins", By = "Hits", Reason = "" }));
        Expect.Equal("""{"format":1,"id":"ab12","ask":{"kind":"look","mods":{"ann.skins":"1.2.0"}}}""", Text(new Ask("look") { Mods = new() { ["ann.skins"] = "1.2.0" } }));
    }

    public static void OtherPlansAreRefusedWithAReason()
    {
        Expect.Throws<FormatException>(() => Plan.Parse(Valid.Replace("\"format\": 2", "\"format\": 3, \"news\": 1")), "format 3");
        Expect.Throws<FormatException>(() => Plan.Parse(Valid.Replace("\"play\"", "\"index\"")), "\"index\"");
        Expect.Throws<FormatException>(() => Plan.Parse(Valid.Replace("\"session\": \"session.json\", ", "")), "session");
        Expect.Throws<FormatException>(() => Plan.Parse("{"), "not valid");
        Expect.Throws<FormatException>(() => Plan.Parse("{}"), "not valid");
    }
}

/// <summary>What the runtime takes from the list of files of a mod.</summary>
internal static class PackageTests
{
    const string Sounds = "\"content/sounds/clap.ogg\": \"aa\"", Words = "\"content/words.txt\": \"bb\"", Dll = "\"Mod.dll\": \"cc\"";

    /// <summary>A mod with nothing but its list, as the launcher writes it. None of the files in it exist.</summary>
    static ModEntry Entry(string? list)
    {
        string folder = Directory.CreateDirectory(Path.Combine(TestFiles.Run, "packages", Path.GetRandomFileName())).FullName;
        if (list is not null) File.WriteAllText(Path.Combine(folder, "manifest.json"), list);
        return new ModEntry("a.b", "B", "1.0.0", folder, new ModCode(new CodeFile("Mod.dll", "cc"), [new CodeFile("Lib.dll", "dd")]), [], [], [], [], []);
    }

    static ModEntry With(params string[] files) =>
        Entry($$"""{ "format": 1, "manifest": { "id": "a.b", "description": "Claps.", "tags": [] }, "files": { {{string.Join(", ", files)}} } }""");

    public static void ContentBelongsToTheBuild()
    {
        using var capture = new LogCapture();
        var mod = With(Dll, Sounds, Words);
        Expect.Equal("Claps.", mod.Package.Description);
        Expect.Equal($"cc\ndd\n{mod.Package.Content}", mod.Files);
        Expect.Equal(64, mod.Package.Content.Length);
        Expect.Equal(null, mod.Package.Icon);
        mod = Entry("""{ "manifest": { "description": "Claps.", "icon": "art/icon.png" }, "files": {} }""");
        Expect.Equal(Path.Combine(mod.Folder, "art", "icon.png"), mod.Package.Icon);
        mod = With(Dll, Sounds, Words);
        Expect.Equal(mod.Files, With(Words, Sounds, Dll).Files);
        Expect.Equal(mod.Files, With("\"Content/Sounds/CLAP.ogg\": \"aa\"", Words).Files);
        Expect.Equal(mod.Files, With(Sounds, Words, "\"README.md\": \"ee\"", "\"icon.png\": \"ff\"", "\"contents.txt\": \"ff\"").Files);

        string[][] others = [[], [Words], [Sounds], [Sounds, "\"content/words.txt\": \"b0\""], [Sounds, "\"content/word.txt\": \"bb\""], [Sounds, Words, "\"content/more\": \"bb\""]];
        Expect.Equal(others.Length + 1, others.Select(files => With(files).Files).Append(mod.Files).Distinct().Count());
        Expect.Equal("cc\ndd\n", With(Dll).Files);
        Expect.Equal("", capture.Text);
    }

    public static void AModWorksWithoutItsList()
    {
        using var capture = new LogCapture();
        foreach (string? list in (string?[])[null, "", "{", "[]", "{}", "{ \"files\": {}, \"manifest\": {} }", "{ \"files\": { \"content/x\": 1 }, \"manifest\": { \"description\": \"\" } }"])
        {
            var mod = Entry(list);
            Expect.Equal(new Package("", "unknown"), mod.Package);
            Expect.True(mod.Files != With().Files, "friends do not take it for the same");
            Expect.Contains("The list of files of B cannot be read", capture.Lines[^1]);
        }
        Expect.Equal(7, capture.Lines.Count);
    }
}

internal static class SessionTests
{
    sealed class Clock : TimeProvider
    {
        public long Seconds;
        public override long TimestampFrequency => 1;
        public override long GetTimestamp() => Seconds;
        public override DateTimeOffset GetUtcNow() => DateTimeOffset.UnixEpoch.AddSeconds(Seconds);
    }

    public static void FileFollowsTheSession()
    {
        string path = Path.Combine(TestFiles.Run, "one", "session.json");
        var clock = new Clock { Seconds = 100 };
        static ModEntry Entry(string id) => new(id, id, "1.0.0", "", null, [], [], [], [], []);
        var session = new Session(path, "default", [Entry("a.b"), Entry("a.c")], clock);
        JsonElement Read() => JsonDocument.Parse(File.ReadAllText(path)).RootElement;

        session.SetState("starting");
        Expect.Equal("waiting", Read().GetProperty("mods")[0].GetProperty("state").GetString());
        session.ModLoaded(Entry("a.b"));
        session.ModFailed(Entry("a.c"), "no luck");
        session.ModLoaded(Entry("a.later"));
        session.Flush();
        Expect.Equal("waiting", Read().GetProperty("mods")[0].GetProperty("state").GetString());
        clock.Seconds++;
        session.Flush();
        Expect.Equal("loaded", Read().GetProperty("mods")[0].GetProperty("state").GetString());
        Expect.Equal("no luck", Read().GetProperty("mods")[1].GetProperty("problem").GetString());
        Expect.Equal("a.later", Read().GetProperty("mods")[2].GetProperty("id").GetString());

        // Another program that reads the file must neither fail nor stop later updates.
        session.AddError("a.b", "oops");
        clock.Seconds++;
        using (File.Open(path, FileMode.Open, FileAccess.Read, FileShare.Read)) session.Flush();
        clock.Seconds++;
        session.Flush();
        Expect.Equal("oops", Read().GetProperty("errors")[0].GetProperty("text").GetString());
        Expect.Equal(Environment.ProcessId, Read().GetProperty("process").GetInt32());
        session.SetState("closed");
        Expect.Equal("closed", Read().GetProperty("state").GetString());
    }
}
