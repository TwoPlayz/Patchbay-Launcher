using System.Diagnostics.CodeAnalysis;
using System.Runtime.InteropServices;
using Patchbay.Interop;

[assembly: GameBuild("0000000000000000000000000000000000000000000000000000000000000000", "1111111111111111111111111111111111111111111111111111111111111111")]

// Positions refer to the classes in FakeGame.cs of the test project.

namespace Il2CppSystem
{
    [GameType(0, 20), OriginalName("Action`1")]
    public class Action_1<T> : Il2CppDelegate
    {
        public Action_1(ObjectPointer pointer) : base(pointer) { }

        public void Invoke(T obj)
        {
            GameCall call = default;
            call.Begin<Action_1<T>>(1, this);
            call.Arg<T>(ref obj);
            call.Invoke();
        }

        [return: NotNullIfNotNull(nameof(handler))]
        public static implicit operator Action_1<T>?(System.Action<T>? handler) => Create<Action_1<T>>(handler);
    }

    [GameType(0, 21), OriginalName("Func`2")]
    public class Func_2<T, TResult> : Il2CppDelegate
    {
        public Func_2(ObjectPointer pointer) : base(pointer) { }

        public TResult Invoke(T arg)
        {
            GameCall call = default;
            call.Begin<Func_2<T, TResult>>(1, this);
            call.Arg<T>(ref arg);
            call.Invoke();
            return call.Result<TResult>();
        }

        [return: NotNullIfNotNull(nameof(handler))]
        public static implicit operator Func_2<T, TResult>?(System.Func<T, TResult>? handler) => Create<Func_2<T, TResult>>(handler);
    }
}

namespace Game
{
    [GameType(1, 0)]
    [StructLayout(LayoutKind.Explicit, Size = 12)]
    public struct Vector3
    {
        [FieldOffset(0)] public float x;
        [FieldOffset(4)] public float y;
        [FieldOffset(8)] public float z;

        public void Scale(float factor)
        {
            GameCall call = default;
            call.Begin<Vector3>(0, null);
            RefSlot<Vector3> self = default;
            self.Load(ref this);
            call.Self<Vector3>(ref self);
            call.Arg<float>(ref factor);
            call.Invoke();
            self.Store(ref this);
        }

        public float Length()
        {
            GameCall call = default;
            call.Begin<Vector3>(1, null);
            RefSlot<Vector3> self = default;
            self.Load(ref this);
            call.Self<Vector3>(ref self);
            call.Invoke();
            self.Store(ref this);
            return call.Result<float>();
        }
    }

    [GameType(1, 1)]
    public enum Mode : byte
    {
        Easy,
        Hard = 7,
    }

    [GameType(1, 2)]
    public class HitInfo : Il2CppStruct
    {
        public HitInfo(ObjectPointer pointer) : base(pointer) { }

        public HitInfo() : base(GameObjects.New<HitInfo>()) { }

        public string? name
        {
            get => GameField.Get<HitInfo, string?>(this, 0);
            set => GameField.Set<HitInfo, string?>(this, 0, value);
        }

        public int points
        {
            get => GameField.Get<HitInfo, int>(this, 1);
            set => GameField.Set<HitInfo, int>(this, 1, value);
        }

        public Vector3 at
        {
            get => GameField.Get<HitInfo, Vector3>(this, 2);
            set => GameField.Set<HitInfo, Vector3>(this, 2, value);
        }

        public int Double()
        {
            GameCall call = default;
            call.Begin<HitInfo>(0, this);
            call.Invoke();
            return call.Result<int>();
        }
    }

    [GameType(1, 3)]
    [StructLayout(LayoutKind.Explicit, Size = 72)]
    public struct Big
    {
        [FieldOffset(0)] public long first;
        [FieldOffset(64)] public long last;
    }

    [GameType(1, 4)]
    public class IMeasure : Il2CppObject
    {
        public IMeasure(ObjectPointer pointer) : base(pointer) { }

        public float Length()
        {
            GameCall call = default;
            call.Begin<IMeasure>(0, this);
            call.Invoke();
            return call.Result<float>();
        }
    }

    [GameType(1, 5)]
    public class Player : Il2CppObject
    {
        public Player(ObjectPointer pointer) : base(pointer) { }

        public Player(string? name) : base(GameObjects.New<Player>())
        {
            GameCall call = default;
            call.Begin<Player>(0, this);
            call.Arg<string?>(ref name);
            call.Invoke();
        }

        public int score
        {
            get => GameField.Get<Player, int>(this, 0);
            set => GameField.Set<Player, int>(this, 0, value);
        }

        public string? name
        {
            get => GameField.Get<Player, string?>(this, 1);
            set => GameField.Set<Player, string?>(this, 1, value);
        }

        public Player? friend
        {
            get => GameField.Get<Player, Player?>(this, 2);
            set => GameField.Set<Player, Player?>(this, 2, value);
        }

        public HitInfo lastHit
        {
            get => GameField.Get<Player, HitInfo>(this, 3);
            set => GameField.Set<Player, HitInfo>(this, 3, value);
        }

        public static int Count
        {
            get => GameField.GetStatic<Player, int>(4);
            set => GameField.SetStatic<Player, int>(4, value);
        }

        public static string? Title
        {
            get => GameField.GetStatic<Player, string?>(5);
            set => GameField.SetStatic<Player, string?>(5, value);
        }

        public Il2CppArray<int>? hits
        {
            get => GameField.Get<Player, Il2CppArray<int>?>(this, 6);
            set => GameField.Set<Player, Il2CppArray<int>?>(this, 6, value);
        }

        public double Mix(int a, float b, long c, double d, int e, float f)
        {
            GameCall call = default;
            call.Begin<Player>(1, this);
            call.Arg<int>(ref a);
            call.Arg<float>(ref b);
            call.Arg<long>(ref c);
            call.Arg<double>(ref d);
            call.Arg<int>(ref e);
            call.Arg<float>(ref f);
            call.Invoke();
            return call.Result<double>();
        }

        public Vector3 Move(Vector3 by, float scale)
        {
            GameCall call = default;
            call.Begin<Player>(2, this);
            call.Arg<Vector3>(ref by);
            call.Arg<float>(ref scale);
            call.Invoke();
            return call.Result<Vector3>();
        }

        public string? Describe()
        {
            GameCall call = default;
            call.Begin<Player>(3, this);
            call.Invoke();
            return call.Result<string?>();
        }

        public static int Parse(string? text)
        {
            GameCall call = default;
            call.Begin<Player>(4, null);
            call.Arg<string?>(ref text);
            call.Invoke();
            return call.Result<int>();
        }

        public void Swap(ref int number, ref string? text)
        {
            GameCall call = default;
            call.Begin<Player>(5, this);
            RefSlot<int> slot = default;
            slot.Load(ref number);
            call.Ref<int>(ref slot);
            RefSlot<string?> slot_2 = default;
            slot_2.Load(ref text);
            call.Ref<string?>(ref slot_2);
            call.Invoke();
            slot.Store(ref number);
            slot_2.Store(ref text);
        }

        public bool TryHit(HitInfo previous, out HitInfo hit)
        {
            GameCall call = default;
            call.Begin<Player>(6, this);
            call.Arg<HitInfo>(ref previous);
            RefSlot<HitInfo> slot = default;
            hit = null!;
            slot.Load(ref hit);
            call.Ref<HitInfo>(ref slot);
            call.Invoke();
            slot.Store(ref hit);
            return call.Result<bool>();
        }

        public T Echo<T>(T value)
        {
            GameCall call = default;
            call.Begin<Player>(7, this);
            call.TypeArg<T>();
            call.Arg<T>(ref value);
            call.Invoke();
            return call.Result<T>();
        }

        public int Score(int value)
        {
            GameCall call = default;
            call.Begin<Player>(8, this);
            call.Arg<int>(ref value);
            call.Invoke();
            return call.Result<int>();
        }

        [OriginalName("Score")]
        public int Score_2(string? value)
        {
            GameCall call = default;
            call.Begin<Player>(9, this);
            call.Arg<string?>(ref value);
            call.Invoke();
            return call.Result<int>();
        }

        public void Finish(int score)
        {
            GameCall call = default;
            call.Begin<Player>(10, this);
            call.Arg<int>(ref score);
            call.Invoke();
        }

        public static int Measure(nint text)
        {
            GameCall call = default;
            call.Begin<Player>(11, null);
            call.Arg<nint>(ref text);
            call.Invoke();
            return call.Result<int>();
        }

        public int? Bonus(int? value)
        {
            GameCall call = default;
            call.Begin<Player>(12, this);
            call.Arg<int?>(ref value);
            call.Invoke();
            return call.Result<int?>();
        }

        public Big Grow(Big value)
        {
            GameCall call = default;
            call.Begin<Player>(13, this);
            call.Arg<Big>(ref value);
            call.Invoke();
            return call.Result<Big>();
        }

        public string? Rename(string? newName)
        {
            GameCall call = default;
            call.Begin<Player>(14, this);
            call.Arg<string?>(ref newName);
            call.Invoke();
            return call.Result<string?>();
        }

        public Mode Harder(Mode mode)
        {
            GameCall call = default;
            call.Begin<Player>(15, this);
            call.Arg<Mode>(ref mode);
            call.Invoke();
            return call.Result<Mode>();
        }

        public static int Never()
        {
            GameCall call = default;
            call.Begin<Player>(16, null);
            call.Invoke();
            return call.Result<int>();
        }

        public static int Tick(int value)
        {
            GameCall call = default;
            call.Begin<Player>(17, null);
            call.Arg<int>(ref value);
            call.Invoke();
            return call.Result<int>();
        }
    }

    [GameType(1, 6)]
    public class Boss : Player
    {
        public Boss(ObjectPointer pointer) : base(pointer) { }
    }

    [GameType(1, 7), OriginalName("Holder`1")]
    public class Holder_1<T> : Il2CppObject
    {
        public Holder_1(ObjectPointer pointer) : base(pointer) { }

        public Holder_1() : base(GameObjects.New<Holder_1<T>>()) { }

        public T Exchange(T value)
        {
            GameCall call = default;
            call.Begin<Holder_1<T>>(0, this);
            call.Arg<T>(ref value);
            call.Invoke();
            return call.Result<T>();
        }
    }
}
