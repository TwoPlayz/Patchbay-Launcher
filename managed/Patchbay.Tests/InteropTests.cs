using System.Runtime.CompilerServices;
using Game;
using Il2CppSystem;
using Patchbay.Internal;
using Patchbay.Interop;

namespace Patchbay.Tests;

/// <summary>Calls the fake game through the generated code, as mods do.</summary>
internal static class InteropTests
{
    static bool started;

    /// <summary>Starts the fake game for this thread. Every test class that uses it calls this first.</summary>
    internal static unsafe void Start()
    {
        if (started) return;
        started = true;
        FakeGame.Start();
        Runtime.Host.Use(FakeIl2Cpp.Host());
        Il2Cpp.Start(Runtime.Host.Export, FakeIl2Cpp.Host()->Call);
        GameThread.ClaimMain();
    }

    static InteropTests() => Start();

    internal static Player NewPlayer(string name = "Ada", int score = 0) => new(name) { score = score };

    public static void FieldsOfEveryKind()
    {
        var ada = NewPlayer("Ada", 5);
        var bob = NewPlayer("Bob");
        Expect.Equal(5, ada.score);
        Expect.Equal("Ada", ada.name);
        ada.name = null;
        Expect.Equal(null, ada.name);
        Expect.Equal(null, ada.friend);
        int barriers = FakeIl2Cpp.Barriers;
        ada.friend = bob;
        Expect.True(FakeIl2Cpp.Barriers > barriers, "the collector hears about a stored reference");
        Expect.Equal(bob, ada.friend);
        Expect.True(ReferenceEquals(ada.friend, ada.friend), "no new C# object for every look");
        ada.hits = new[] { 1, 2, 3 };
        Expect.Sequence([1, 2, 3], ada.hits!);
        Player.Count = 41;
        Player.Title = "Tour";
        Expect.Equal(41, Player.Count);
        Expect.Equal("Tour", Player.Title);
        Expect.Equal(1, FakeGame.StaticConstructors);
    }

    public static void StructWithReferencesIsACopy()
    {
        var ada = NewPlayer();
        ada.lastHit = new HitInfo { name = "crit", points = 9, at = new Vector3 { x = 1, y = 2, z = 3 } };
        var hit = ada.lastHit;
        Expect.Equal("crit", hit.name);
        Expect.Equal(3f, hit.at.z);
        hit.points = 1;
        Expect.Equal(9, ada.lastHit.points);
        Expect.Equal(2, hit.Double());
        Expect.Equal(2, hit.points);
        Expect.Throws<ArgumentNullException>(() => ada.lastHit = null!, "is a struct in the game");
    }

    public static void ArgumentsReachTheRightRegisters()
    {
        var ada = NewPlayer(score: 7);
        Expect.Equal(7 + 1 + 20.0 + 300 + 4000 + 50000 + 600000, ada.Mix(1, 2f, 3, 4.0, 5, 6f));
        Expect.Equal(-1 - 0.5 * 10 + 7, ada.Mix(-1, -0.5f, 0, 0, 0, 0));
        Expect.Equal(6, Player.Tick(5));
        Expect.Equal(Mode.Hard, ada.Harder(Mode.Easy));
        Expect.Equal(8, ada.Bonus(7));
        Expect.Equal(null, ada.Bonus(null));
    }

    public static void StructsByValueAndLargeResults()
    {
        var ada = NewPlayer(score: 1);
        var moved = ada.Move(new Vector3 { x = 1, y = 2, z = 3 }, 2f);
        Expect.Equal((3f, 5f, 7f), (moved.x, moved.y, moved.z));
        var grown = ada.Grow(new Big { first = 10, last = 20 });
        Expect.Equal((11L, 22L), (grown.first, grown.last));
        var vector = new Vector3 { x = 3, y = 4 };
        Expect.Equal(5f, vector.Length());
        vector.Scale(2);
        Expect.Equal((6f, 8f), (vector.x, vector.y));
    }

    public static void RefAndOut()
    {
        var ada = NewPlayer();
        int number = 5;
        string? text = "new";
        ada.Swap(ref number, ref text);
        Expect.Equal((-5, "was new"), (number, text));
        text = null;
        ada.Swap(ref number, ref text);
        Expect.Equal("was ", text);
        var before = new HitInfo { name = "a", points = 1 };
        Expect.True(ada.TryHit(before, out var hit), "true comes back although the register holds garbage");
        Expect.Equal(("a!", 2), (hit.name, hit.points));
        before.points = -1;
        Expect.True(!ada.TryHit(before, out _), "so does false");
    }

    public static unsafe void PointersAreHandedOverAsTheyAre()
    {
        fixed (char* text = "four") Expect.Equal(4, Player.Measure((nint)text));
    }

    public static void VirtualMethodsAndInterfaces()
    {
        var ada = NewPlayer();
        Expect.Equal("player Ada", ada.Describe());
        var boss = NewBoss("Eve");
        Expect.Equal("boss Eve", boss.Describe());
        Expect.Equal("player Ada", ada.Describe());
        Expect.True(boss.Is<Boss>() && !ada.Is<Boss>(), "the real class counts");
        Expect.Equal(null, ada.As<Boss>());
        Expect.Throws<InvalidCastException>(() => ada.Cast<Boss>(), "is a Game.Player, not a Boss");
        // The method of a struct wants the value, but behind an interface there is a box.
        var measure = Il2CppObject.Box(new Vector3 { x = 3, y = 4 }).Cast<IMeasure>();
        Expect.Equal(5f, measure.Length());
        Expect.Equal(3f, measure.Unbox<Vector3>().x);
        Expect.Throws<InvalidCastException>(() => measure.Unbox<int>(), "not a System.Int32");
        Expect.Equal("a Player", ada.ToString());
    }

    sealed class Fan(string name) : Player(name);

    enum Mood { Happy }

    /// <summary>What the checker says about classes of a mod (PB2011).</summary>
    public static void OnlyCSharpKnowsTheClassesOfAMod()
    {
        Player fan = new Fan("Kim"), ada = NewPlayer();
        Expect.True(fan is Fan && ada is not Fan, "C# can tell");
        Expect.True(ReferenceEquals(fan, fan.As<Fan>()) && ReferenceEquals(fan, fan.Cast<Fan>()), "it is the same object");
        Expect.True(ReferenceEquals(fan, Il2CppObject.Box(fan)), "it is an object already");
        Action[] refused =
        [
            () => fan.Is<Fan>(), () => fan.Unbox<Fan>(), () => ada.As<Fan>(), () => ada.Cast<Fan>(),
            () => ada.Unbox<Mood>(), () => Il2CppObject.Box(Mood.Happy), () => Il2CppObject.Box(new List<int>()),
        ];
        foreach (var use in refused) Expect.Throws<NotSupportedException>(use);
    }

    internal static Player NewBoss(string name)
    {
        nint address = FakeIl2Cpp.NewObject(FakeGame.Boss);
        return new Player(new ObjectPointer(address)) { name = name };
    }

    public static void GenericMethodsAndClasses()
    {
        var ada = NewPlayer();
        for (int round = 0; round < 2; round++)
        {
            Expect.Equal(3, ada.Echo(3));
            Expect.Equal(1.5f, ada.Echo(1.5f));
            Expect.Equal("x", ada.Echo<string?>("x"));
            Expect.Equal(2f, ada.Echo(new Vector3 { y = 2 }).y);
            Expect.Equal(ada, ada.Echo(ada));
        }
        var numbers = new Holder_1<int>();
        numbers.Exchange(4);
        Expect.Equal(4, numbers.Exchange(5));
        var names = new Holder_1<string?>();
        names.Exchange("first");
        Expect.Equal("first", names.Exchange(null));
        Expect.Equal(null, names.Exchange(null));
        var places = new Holder_1<Vector3>();
        places.Exchange(new Vector3 { z = 9 });
        Expect.Equal(9f, places.Exchange(default).z);
    }

    public static void ArraysOfEveryKind()
    {
        var numbers = new Il2CppArray<int>(3) { [1] = 5 };
        Expect.Sequence([0, 5, 0], numbers);
        numbers.AsSpan().Fill(7);
        Expect.Equal(7, numbers[2]);
        Expect.Throws<IndexOutOfRangeException>(() => numbers[3] = 1, "has 3 elements");
        var names = new Il2CppArray<string?>(["a", null]);
        Expect.Equal("a", names[0]);
        Expect.Equal(null, names[1]);
        var hits = new Il2CppArray<HitInfo>(2);
        hits[1] = new HitInfo { name = "b", points = 3 };
        Expect.Equal(("b", 3), (hits[1].name, hits[1].points));
        Expect.Equal(0, hits[0].points);
        Expect.Throws<NotSupportedException>(() => hits.AsSpan(), "Use the indexer");
        var modes = new Il2CppArray<Mode>([Mode.Easy, Mode.Hard]);
        Expect.Equal(Mode.Hard, modes[1]);
        Expect.Equal(numbers, numbers.Cast<Il2CppArray<int>>());
    }

    public static void ExceptionsOfTheGameArriveAsCSharp()
    {
        Expect.Equal(12, Player.Parse("12"));
        var exception = Expect.Throws<Il2CppException>(() => Player.Parse("x"), "Exception: \"x\" is no number");
        Expect.Equal("System.Exception", exception.TypeName);
        Expect.Contains("at Game.Player.Parse", exception.ToString());
        Expect.Equal(13, Player.Parse("13"));
    }

    public static void MissingCodeIsExplained() =>
        Expect.Throws<MissingMethodException>(() => Player.Never(), "Game.Player.Never() has no code in the game");

    public static void OtherThreadsAreRefused()
    {
        var ada = NewPlayer();
        var failure = Task.Run(() => Expect.Throws<InvalidOperationException>(() => ada.Score(1), "MainThread.Run")).Wait(5000);
        Expect.True(failure, "it does not hang");
        Expect.Equal(0, ada.score);
    }

    public static void OverloadsAreDifferentMethods()
    {
        var ada = NewPlayer();
        Expect.Equal(5, ada.Score(5));
        Expect.Equal(8, ada.Score_2("abc"));
    }

    public static void HandlesAreGivenBack()
    {
        int before = FakeIl2Cpp.StrongHandles;
        CreateMany();
        GC.Collect();
        GC.WaitForPendingFinalizers();
        Expect.True(FakeIl2Cpp.StrongHandles >= before + 100, "the finaliser does not touch the game");
        DeadHandles.Free();
        Expect.True(FakeIl2Cpp.StrongHandles < before + 100, $"{FakeIl2Cpp.StrongHandles} handles are left");
    }

    [MethodImpl(MethodImplOptions.NoInlining)]
    static void CreateMany()
    {
        for (int i = 0; i < 100; i++) NewPlayer();
    }
}

/// <summary>C# code called by the game through delegates.</summary>
internal static class DelegateTests
{
    static DelegateTests() => InteropTests.Start();

    public static void CallbacksWithEveryKindOfArgument()
    {
        var seen = new List<string>();
        Action_1<int> numbers = (System.Action<int>)(value => seen.Add($"{value}"));
        numbers.Invoke(-3);
        Action_1<string?> names = (System.Action<string?>)(value => seen.Add(value ?? "null"));
        names.Invoke("x");
        names.Invoke(null);
        // This one goes through the invoker, as shared generic code does.
        Action_1<Vector3> places = (System.Action<Vector3>)(value => seen.Add($"{value.z}"));
        places.Invoke(new Vector3 { z = 4 });
        Expect.Sequence(["-3", "x", "null", "4"], seen);
    }

    public static void CallbacksWithResults()
    {
        Func_2<float, double> half = (System.Func<float, double>)(value => value / 2);
        Expect.Equal(1.25, half.Invoke(2.5f));
        Func_2<string?, string?> twice = (System.Func<string?, string?>)(value => value + value);
        Expect.Equal("abab", twice.Invoke("ab"));
        Func_2<Vector3, Vector3> flip = (System.Func<Vector3, Vector3>)(value => new Vector3 { x = value.z, z = value.x });
        Expect.Equal((3f, 1f), (flip.Invoke(new Vector3 { x = 1, z = 3 }).x, flip.Invoke(new Vector3 { x = 1, z = 3 }).z));
    }

    public static void SameHandlerGivesTheSameDelegate()
    {
        System.Action<int> handler = static _ => { };
        Action_1<int>? first = handler, second = handler;
        Expect.Equal(first, second);
        System.Action<int> other = static _ => { };
        Action_1<int>? third = other;
        Expect.True(first != third, "another handler is another delegate");
    }

    public static void CollectedDelegatesAreReplaced()
    {
        int calls = 0;
        System.Action<int> handler = _ => calls++;
        Action_1<int> first = handler;
        FakeIl2Cpp.Collect(first.Pointer);
        Action_1<int> second = handler;
        Expect.True(first != second, "a new one was made");
        second.Invoke(1);
        Expect.Equal(1, calls);
        // Many short-lived ones lead to a clean-up, which must leave the living ones alone.
        for (int i = 0; i < 300; i++)
        {
            int copy = i;
            Action_1<int> temporary = (System.Action<int>)(_ => calls += copy);
            unsafe { FakeIl2Cpp.Collect(*(nint*)(temporary.Pointer + 0x20)); }
        }
        second.Invoke(1);
        Expect.Equal(2, calls);
    }

    public static void FailingCallbackDoesNotReachTheGame()
    {
        using var capture = new LogCapture();
        Func_2<float, double> bad = (System.Func<float, double>)(_ => throw new InvalidOperationException("oh no"));
        Expect.Equal(0.0, bad.Invoke(1));
        Expect.Contains("oh no", capture.Text);
        Expect.Contains("DelegateTests", capture.Text);
    }

    public static void WrongSignatureIsRefused() =>
        Expect.Throws<ArgumentException>(() => Il2CppDelegate.Create<Action_1<int>>((System.Action<string>)(static _ => { })), "does not have the parameters");
}
