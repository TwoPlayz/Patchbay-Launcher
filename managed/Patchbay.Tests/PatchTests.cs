using System.Diagnostics;
using Game;
using Patchbay.Internal;
using Patchbay.Interop;
using Patchbay.Runtime;

namespace Patchbay.Tests;

/// <summary>Patches on methods of the fake game, called through the hooked machine code.</summary>
internal static class PatchTests
{
    static PatchTests() => InteropTests.Start();

    /// <summary>Puts the patches of a class in place until it is disposed.</summary>
    sealed class Installed : IDisposable
    {
        readonly LogCapture capture = new();
        public string Log => capture.Text;
        public List<string> Lines => capture.Lines;

        public Installed(params Type[] types)
        {
            var problems = new List<string>();
            foreach (var (method, patch) in PatchBinder.Bind(types, capture.Log, problems)) PatchChain.Add(method, patch);
            Expect.Equal("", string.Join('\n', problems));
            Seen.Clear();
        }

        public void Dispose()
        {
            PatchChain.RemoveAll(capture.Log);
            capture.Dispose();
        }
    }

    static readonly List<string> Seen = [];

    static class ReadsEverything
    {
        [Before(typeof(Player), nameof(Player.Mix))]
        static void Before(Player self, int a, float b, long c, double d, int e, float f, double result) => Seen.Add($"{self.name} {a} {b} {c} {d} {e} {f} {result}");

        [After(typeof(Player), "Mix")]
        static void After(Il2CppObject self, float f, int a, ref double result)
        {
            Seen.Add($"{self.TypeName} {f} {a} {result}");
            result = -result;
        }
    }

    public static void ParametersAreFoundByName()
    {
        var ada = InteropTests.NewPlayer();
        using (new Installed(typeof(ReadsEverything)))
        {
            Expect.Equal(-654321.0, ada.Mix(1, 2f, 3, 4.0, 5, 6f));
            Expect.Sequence(["Ada 1 2 3 4 5 6 0", "Game.Player 6 1 654321"], Seen);
        }
        Expect.Equal(654321.0, ada.Mix(1, 2f, 3, 4.0, 5, 6f));
    }

    static class ChangesArguments
    {
        [Before(typeof(Player), "Mix")]
        static void Mix(ref int a, ref float b, ref double d, ref int e, ref float f) => (a, b, d, e, f) = (a + 1, 0, d / 2, e + 1, 0.5f);

        [Before(typeof(Player), "Rename")]
        static void Rename(ref string? newName) => newName += "?";

        [Before(typeof(Player), "Swap")]
        static void Swap(ref int number, ref string? text) => (number, text) = (number + 1, text + "!");

        [Before(typeof(Vector3), "Scale")]
        static void Scale(ref Vector3 self, ref float factor) => (self.x, factor) = (100, factor + 1);
    }

    public static void BeforeChangesWhatTheGameGets()
    {
        using var patches = new Installed(typeof(ChangesArguments));
        var ada = InteropTests.NewPlayer();
        Expect.Equal(2 + 300 + 2000 + 60000 + 50000.0, ada.Mix(1, 2f, 3, 4.0, 5, 6f));
        ada.Rename("Bob");
        Expect.Equal("Bob?", ada.name);
        int number = 1;
        string? text = "a";
        ada.Swap(ref number, ref text);
        Expect.Equal((-2, "was a!"), (number, text));
        var vector = new Vector3 { x = 1, y = 1 };
        vector.Scale(2);
        Expect.Equal((300f, 3f), (vector.x, vector.y));
        Expect.Equal("", patches.Log);
    }

    static class ReturnsStructs
    {
        [After(typeof(Player), "Move")]
        static void Move(Vector3 by, ref Vector3 result) => result.x += by.z * 100;

        [Before(typeof(Player), "Grow")]
        static Flow Grow(ref Big value, ref Big result)
        {
            if (value.first != 0) return Flow.Continue;
            // What the caller's memory held before must not show.
            Seen.Add($"{result.first} {result.last}");
            result.last = 5;
            return Flow.Skip;
        }

        [After(typeof(Player), "Harder")]
        static void Harder(Mode mode, ref Mode result) => Seen.Add($"{mode} {result}");

        [Replace(typeof(Player), "Bonus")]
        static int? Bonus(int? value, Original<int?> original) => value == 1 ? null : original.Invoke() * 2;
    }

    public static void StructsAndSmallTypes()
    {
        using var patches = new Installed(typeof(ReturnsStructs));
        var ada = InteropTests.NewPlayer();
        Expect.Equal(301f, ada.Move(new Vector3 { x = 1, z = 3 }, 1).x);
        Expect.Equal(8L, ada.Grow(new Big { last = 6, first = 1 }).last);
        var skipped = ada.Grow(default);
        Expect.Equal((0L, 5L), (skipped.first, skipped.last));
        Expect.Equal(Mode.Hard, ada.Harder(Mode.Easy));
        Expect.Sequence(["0 0", "Easy Hard"], Seen);
        Expect.Equal(8, ada.Bonus(3));
        Expect.Equal(null, ada.Bonus(1));
        Expect.Equal("", patches.Log);
    }

    static class Skips
    {
        [Before(typeof(Player), "Finish")]
        static Flow Finish(Player self, int score)
        {
            Seen.Add($"before {score}");
            return score < 0 ? Flow.Skip : Flow.Continue;
        }

        [After(typeof(Player), "Finish")]
        static void Finished() => Seen.Add("after");

        [Before(typeof(Player), "Describe")]
        static Flow Describe(ref string? result)
        {
            result = "skipped";
            return Flow.Skip;
        }
    }

    public static void SkippingLeavesTheMethodOut()
    {
        using var patches = new Installed(typeof(Skips));
        var ada = InteropTests.NewPlayer(score: 3);
        ada.Finish(-1);
        Expect.Equal(3, ada.score);
        ada.Finish(8);
        Expect.Equal(8, ada.score);
        Expect.Sequence(["before -1", "after", "before 8", "after"], Seen);
        Expect.Equal("skipped", ada.Describe());
        // The boss has a method of its own.
        Expect.Equal("boss Eve", InteropTests.NewBoss("Eve").Describe());
    }

    static class TriesToGoOn
    {
        [Before(typeof(Player), "Finish")]
        static Flow Gate() => Flow.Skip;

        [Before(typeof(Player), "Finish", Priority = Priority.First)]
        static Flow Earlier() => Flow.Continue;

        [Before(typeof(Player), "Finish", Priority = Priority.Last)]
        static Flow Later() => Flow.Continue;

        [Replace(typeof(Player), "Finish")]
        static void Finish(Original original)
        {
            Seen.Add("replaced");
            original.Invoke();
        }

        [After(typeof(Player), "Finish")]
        static void Finished() => Seen.Add("after");
    }

    /// <summary>What keeps scores off the leaderboards relies on this.</summary>
    public static void NoOtherPatchUndoesASkip()
    {
        using var patches = new Installed(typeof(TriesToGoOn));
        var ada = InteropTests.NewPlayer(score: 3);
        ada.Finish(8);
        Expect.Equal(3, ada.score);
        Expect.Sequence(["after"], Seen);
    }

    static class Replaces
    {
        [Replace(typeof(Player), "Score", typeof(int), Priority = Priority.High)]
        static int Outer(Player self, ref int value, Original<int> original)
        {
            Seen.Add($"outer {value}");
            value *= 10;
            return original.Invoke() + 1;
        }

        [Replace(typeof(Player), "Score", typeof(int))]
        static int Inner(int value, Original<int> original)
        {
            Seen.Add($"inner {value}");
            return value < 0 ? -1 : original.Invoke() + original.Invoke();
        }

        [Replace(typeof(Player), "Finish")]
        static void Finish(int score, Original original)
        {
            if (score != 0) original.Invoke();
        }

        [Replace(typeof(Player), "Rename")]
        static string? Rename(ref string? newName, Original<string?> original)
        {
            newName = "<" + newName + ">";
            return original.Invoke() + newName;
        }

        [Replace(typeof(Player), "Swap")]
        static void Swap(ref int number, ref string? text, Original original)
        {
            text = "a";
            original.Invoke();
            Seen.Add($"{number} {text}");
            text += "z";
        }
    }

    public static void ReplacementsStack()
    {
        using var patches = new Installed(typeof(Replaces));
        var ada = InteropTests.NewPlayer(score: 1);
        // 1+20=21, 21+20=41, so 21+41+1.
        Expect.Equal(63, ada.Score(2));
        Expect.Equal(0, ada.Score(-3));
        Expect.Sequence(["outer 2", "inner 20", "outer -3", "inner -30"], Seen);
        ada.Finish(0);
        Expect.Equal(41, ada.score);
        ada.Finish(5);
        Expect.Equal(5, ada.score);
        Expect.Equal("Ada<Bob>", ada.Rename("Bob"));
        Expect.Equal("<Bob>", ada.name);
        int number = 4;
        string? text = "unused";
        ada.Swap(ref number, ref text);
        Expect.Equal((-4, "was az"), (number, text));
        Expect.Equal("-4 was a", Seen[^1]);
        Expect.Equal("", patches.Log);
    }

    static class Ordered
    {
        [After(typeof(Player), "Tick")] static void Normal() => Seen.Add("normal");
        [After(typeof(Player), "Tick")] static void Second() => Seen.Add("second");
        [After(typeof(Player), "Tick", Priority = Priority.Last)] static void Last() => Seen.Add("last");
        [After(typeof(Player), "Tick", Priority = Priority.First)] static void First() => Seen.Add("first");
    }

    public static void PriorityThenLoadOrder()
    {
        using var patches = new Installed(typeof(Ordered));
        Expect.Equal(2, Player.Tick(1));
        Expect.Sequence(["first", "normal", "second", "last"], Seen);
    }

    static class GameFails
    {
        [After(typeof(Player), "Parse")]
        static void After(string? text) => Seen.Add($"after {text}");

        [Replace(typeof(Player), "Parse")]
        static int Parse(string? text, Original<int> original)
        {
            if (text != "safe") return original.Invoke();
            try
            {
                return original.Invoke();
            }
            catch (Il2CppException exception)
            {
                Seen.Add(exception.TypeName);
                return -1;
            }
        }
    }

    public static void ExceptionsOfTheGamePassThrough()
    {
        using var patches = new Installed(typeof(GameFails));
        Expect.Equal(5, Player.Parse("5"));
        Expect.Throws<Il2CppException>(() => Player.Parse("x"), "\"x\" is no number");
        Expect.Equal(-1, Player.Parse("safe"));
        Expect.Sequence(["after 5", "System.Exception", "after safe"], Seen);
        Expect.Equal("", patches.Log);
    }

    static class PatchFails
    {
        [After(typeof(Player), "Tick")]
        static void After() => throw new InvalidOperationException("broken patch");

        [After(typeof(Player), "Tick", Priority = Priority.Last)]
        static void Later(int result) => Seen.Add($"{result}");

        [Replace(typeof(Player), "Score", typeof(int))]
        static int Score(int value, Original<int> original)
        {
            if (value == 2) original.Invoke();
            throw new InvalidOperationException("broken replacement");
        }
    }

    public static void FailingPatchesAreSwitchedOff()
    {
        using var patches = new Installed(typeof(PatchFails));
        for (int i = 0; i < 15; i++) Expect.Equal(i + 1, Player.Tick(i));
        Expect.Equal(15, Seen.Count);
        Expect.Equal(10, patches.Lines.Count(line => line.Contains("broken patch")));
        Expect.Contains("PatchFails.After on Player.Tick failed 10 times", patches.Log);
        Expect.Contains("Error [test.mod]", patches.Log);

        var ada = InteropTests.NewPlayer();
        Expect.Equal(1, ada.Score(1));
        // The method ran inside of the patch already, so it does not run again.
        Expect.Equal(3, ada.Score(2));
        Expect.Equal(3, ada.score);
    }

    static class OnAnotherThread
    {
        [After(typeof(Player), "Finish")]
        static void After(Player self) => Seen.Add($"{self.name} {MainThread.IsCurrent}");
    }

    public static void PatchesMayUseTheGameOnItsOtherThreads()
    {
        using var patches = new Installed(typeof(OnAnotherThread));
        var ada = InteropTests.NewPlayer();
        var code = GameClass.Of(typeof(Player)).Methods.Single(method => method.Name == "Finish");
        nint self = ada.Pointer;
        var thread = new Thread(() => { unsafe { ((delegate* unmanaged[Cdecl]<nint, int, nint, void>)code.Code)(self, 1, code.Info); } });
        thread.Start();
        thread.Join();
        Expect.Sequence(["Ada False"], Seen);
        Expect.Equal("", patches.Log);
    }

    static class Constructor
    {
        [Before(typeof(Player), ".ctor")]
        static void New(ref string? name) => name = "Dr. " + name;
    }

    public static void ConstructorsCanBePatched()
    {
        using var patches = new Installed(typeof(Constructor));
        Expect.Equal("Dr. Who", new Player("Who").name);
    }

    static class Wrong
    {
        [After(typeof(Player), "Tick")] static void WrongName(int amount) => Seen.Add($"{amount}");
        [After(typeof(Player), "Tick")] static void WrongType(float value) => Seen.Add($"{value}");
        [After(typeof(Player), "Tick")] static void NoSelf(Player self) => Seen.Add($"{self}");
        [After(typeof(Player), "Score")] static void Ambiguous() => Seen.Add("");
        [After(typeof(Player), "Score", typeof(long))] static void NoOverload() => Seen.Add("");
        [After(typeof(Player), "Scroe")] static void Typo() => Seen.Add("");
        [After(typeof(Player), "score")] static void Property() => Seen.Add("");
        [After(typeof(Boss), "Finish")] static void Inherited() => Seen.Add("");
        [After(typeof(Player), "Echo")] static void Generic() => Seen.Add("");
        [After(typeof(Player), "Never")] static void NoCode() => Seen.Add("");
        [Before(typeof(Player), "Tick")] static Flow NoResult() => Flow.Skip;
        [After(typeof(Player), "Tick")] static int Returns() => 1;
        [Replace(typeof(Player), "Tick")] static float WrongResult() => 1;
        [Replace(typeof(Player), "Tick")] static int WrongOriginal(Original original) => 1;
        [After(typeof(Player), "Finish")] static void RefSelf(ref Player self) => Seen.Add($"{self}");
        [After(typeof(Holder_1<int>), "Exchange")] static void GenericClass() => Seen.Add("");
    }

    sealed class NotStatic
    {
        [After(typeof(Player), "Tick")] void Method() => Seen.Add("");
    }

    public static void MistakesAreExplained()
    {
        using var capture = new LogCapture();
        var problems = new List<string>();
        var bound = PatchBinder.Bind([typeof(Wrong), typeof(NotStatic)], capture.Log, problems);
        Expect.Equal(0, bound.Count);
        string[] expected =
        [
            "The patch Wrong.WrongName cannot be used: the method has no parameter \"amount\"; possible names are value, result.",
            "The patch Wrong.WrongType cannot be used: \"value\" is int in the game, not float.",
            "The patch Wrong.NoSelf cannot be used: the method is static, so there is no \"self\".",
            "The patch Wrong.Ambiguous cannot be used: there are several Player.Score, so add the parameter types to the attribute; there is Player.Score(int value), Player.Score_2(string value).",
            "The patch Wrong.NoOverload cannot be used: no Player.Score has these parameters; there is Player.Score(int value), Player.Score_2(string value).",
            "The patch Wrong.Typo cannot be used: Player has no method \"Scroe\".",
            "The patch Wrong.Property cannot be used: Player.score is a property; patch \"get_score\" or \"set_score\".",
            "The patch Wrong.Inherited cannot be used: Finish is declared by Player, so use typeof(Player).",
            "The patch Wrong.Generic cannot be used: Player.Echo(T value) is generic, and the game shares the code of generic methods between types.",
            "The patch Wrong.NoCode cannot be used: Player.Never() cannot be patched, because it has no code in the game; it is abstract, or Unity removed it because the game never uses it.",
            "The patch Wrong.NoResult cannot be used: it can skip a method that returns int, so it needs a parameter \"ref int result\".",
            "The patch Wrong.Returns cannot be used: an After patch returns void, not int; use \"ref result\" to change the result.",
            "The patch Wrong.WrongResult cannot be used: a replacement returns what the method returns, int, not float.",
            "The patch Wrong.WrongOriginal cannot be used: \"original\" has to be Original<int>, not Original.",
            "The patch Wrong.RefSelf cannot be used: \"self\" cannot be ref.",
            "The patch Wrong.GenericClass cannot be used: Holder_1<int> is generic, and the game shares the code of generic types between them.",
            "The patch NotStatic.Method cannot be used: it has to be static.",
        ];
        Expect.Equal(string.Join('\n', expected), string.Join('\n', problems));
    }

    static class SecondOnMeasure
    {
        [After(typeof(Player), "Measure")] static void After() => Seen.Add("");
    }

    public static void RefusalOfTheLoaderIsPassedOn()
    {
        FakeGame.Unhookable = GameClass.Of(typeof(Player)).Methods.Single(method => method.Name == "Measure").Code;
        Expect.Throws<InvalidOperationException>(() => new Installed(typeof(SecondOnMeasure)), "too short to hook");
        FakeGame.Unhookable = 0;
    }

    static long total;

    static class Hot
    {
        [After(typeof(Player), "Score", typeof(int))]
        static void After(int value, ref int result)
        {
            total += value;
            result++;
        }

        [After(typeof(Player), "Finish")]
        static void AfterObject(Player self, int score) => total += score;
    }

    /// <summary>The target of the project: 10,000 calls per frame are cheap and leave nothing for the collector.</summary>
    public static unsafe void PatchedCallsAreCheap()
    {
        const int Calls = 10_000, Frames = 300;
        var ada = InteropTests.NewPlayer();
        var methods = GameClass.Of(typeof(Player)).Methods;
        var score = methods.First(method => method.Name == "Score");
        var finish = methods.First(method => method.Name == "Finish");
        (double Microseconds, long Bytes) Measure(GameMethod method)
        {
            var code = (delegate* unmanaged[Cdecl]<nint, int, nint, int>)method.Code;
            void Frame()
            {
                for (int i = 0; i < Calls; i++) code(ada.Pointer, 1, method.Info);
            }
            // The JIT compiles hot code again in the background; that is not what a session sees.
            for (int i = 0; i < 100; i++) Frame();
            Thread.Sleep(300);
            for (int i = 0; i < 100; i++) Frame();
            long before = GC.GetAllocatedBytesForCurrentThread();
            // The fastest one, because the others also contain what else the computer did meanwhile.
            double fastest = double.MaxValue;
            for (int i = 0; i < Frames; i++)
            {
                long start = Stopwatch.GetTimestamp();
                Frame();
                fastest = Math.Min(fastest, Stopwatch.GetElapsedTime(start).TotalMicroseconds);
            }
            return (fastest, GC.GetAllocatedBytesForCurrentThread() - before);
        }

        var plain = Measure(score);
        using var patches = new Installed(typeof(Hot));
        var number = Measure(score);
        var withObject = Measure(finish);
        Console.WriteLine($"        {Calls} calls take {plain.Microseconds:F0} us unpatched, {number.Microseconds:F0} us with an After patch, {withObject.Microseconds:F0} us if it takes self");
        Expect.Equal(0L, number.Bytes);
        Expect.Equal(0L, withObject.Bytes);
        Expect.True(number.Microseconds < 3000, "an After patch costs less than 0.3 us per call");
    }
}
