// Ordinary C# for which the compiler writes pointers, `Unsafe` and `MemoryMarshal`. Nothing here may
// be refused.
using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using RebirthClient.Menu;

namespace Fixture;

[InlineArray(8)]
struct Eight
{
    int first;
}

[StructLayout(LayoutKind.Explicit)]
struct Bits
{
    [FieldOffset(0)] public float Number;
    [FieldOffset(0)] public int Raw;
}

interface IShape
{
    static abstract int Corners { get; }
    int Size { get; }
}

record struct Square(int Size) : IShape
{
    public static int Corners => 4;
}

record Person(string Name, int? Age);

enum Speed : byte { Slow, Fast }

static class Memory
{
    static int OnTheStack(int count)
    {
        Span<int> numbers = stackalloc int[count];
        ReadOnlySpan<byte> known = stackalloc byte[] { 1, 2, 3 };
        Span<char> text = count > 9 ? new char[count] : stackalloc char[9];
        numbers.Fill(3);
        return numbers[^1] + known[0] + text.Length;
    }

    static ReadOnlySpan<byte> Utf8() => "Highway"u8;
    static ReadOnlySpan<int> Table() => [1, 2, 3, 5];
    static ReadOnlySpan<byte> Bytes => new byte[] { 1, 2, 3 };

    static int Inline()
    {
        var eight = new Eight();
        eight[0] = 3;
        eight[^1] = 5;
        Span<int> all = eight;
        ReadOnlySpan<int> some = eight[2..4];
        int sum = 0;
        foreach (int number in eight) sum += number;
        return all.Length + some.Length + sum;
    }

    static string Collections(int one, string two)
    {
        List<int> numbers = [one, 2, .. new[] { 3, 4 }];
        ReadOnlySpan<string> texts = [two, "x"];
        Span<object> objects = [one, two];
        int[][] nested = [[1], [2, 3]];
        numbers[0]++;
        return string.Concat(texts) + string.Join(", ", numbers) + objects.Length + nested[1][0];
    }

    static int Reference(int[] numbers, ref int other)
    {
        ref int smallest = ref numbers[0];
        foreach (ref int number in numbers.AsSpan())
            if (number < smallest) smallest = ref number;
        ref int chosen = ref other;
        if (smallest > other) chosen = ref smallest;
        return Interlocked.Increment(ref chosen);
    }

    static float Convert(int raw) => new Bits { Raw = raw }.Number + BitConverter.Int32BitsToSingle(raw);
}

static class Language
{
    static int Corners<T>(T shape) where T : struct, IShape => T.Corners * shape.Size + typeof(T).Name.Length;

    static T Largest<T>(IEnumerable<T> all) where T : IComparable<T>, new()
    {
        T largest = new();
        foreach (T one in all)
            if (one.CompareTo(largest) > 0) largest = one;
        return largest;
    }

    static async Task<int> Later(CancellationToken stop)
    {
        await Task.Delay(10, stop).ConfigureAwait(false);
        var lines = new List<string>();
        await foreach (string line in Lines()) lines.Add(line);
        await using var stream = new MemoryStream();
        using var reader = new StreamReader(stream, Encoding.UTF8);
        return lines.Count + (await reader.ReadToEndAsync(stop)).Length;
    }

    static async IAsyncEnumerable<string> Lines()
    {
        for (int i = 0; i < 3; i++)
        {
            await Task.Yield();
            yield return $"{i}";
        }
    }

    static IEnumerable<int> Numbers(int count)
    {
        try
        {
            for (int i = 0; i < count; i++) yield return i;
        }
        finally
        {
            Console.WriteLine("done");
        }
    }

    static string Describe(object? any) => any switch
    {
        null => "nothing",
        int and > 3 => "large",
        string { Length: 0 } => "empty",
        Person { Age: { } age } person => $"{person with { Age = age + 1 }}",
        IShape shape => $"{shape.Size:000}",
        Speed.Fast => nameof(Speed.Fast),
        int[] and [1, .., var last] => $"{last}",
        _ => any.ToString() ?? "",
    };

    static decimal Mix(Speed speed, char letter, bool flag, long number, double part)
    {
        speed = flag ? Speed.Slow : (Speed)((int)speed + 1);
        uint bits = (uint)number >> 3 | (uint)letter;
        checked { number = (long)part + bits; }
        nint size = (nint)number;
        return (decimal)part + size + (byte)speed + (flag ? 1 : 0) + (sbyte)letter;
    }

    static int Lambdas(int start)
    {
        int count = start;
        Action add = () => count++;
        Func<int, Func<int, int>> curry = a => b => a + b + count;
        EventHandler<EventArgs> handler = static (sender, args) => Console.WriteLine(sender);
        add += () => count += 2;
        add();
        handler(null, EventArgs.Empty);
        int Local(ref int value) => value += start;
        return curry(1)(2) + Local(ref count);
    }

    static string Text(DateTime time, Speed speed) =>
        $"{time:yyyy-MM-dd} {speed} {time.Ticks,8} {speed.ToString("D")}" + time.ToString(CultureInfo.InvariantCulture);

    static object Query(IEnumerable<Person> people) =>
        from person in people
        where person.Age > 3
        orderby person.Name descending
        group person by person.Age into ages
        select new { ages.Key, Count = ages.Count() };

    static (int, string) Tuples((int Number, string Text) pair)
    {
        var (number, text) = pair;
        (number, var other) = (text.Length, number);
        return (number + other, text);
    }

    static string Json(Person person) => JsonSerializer.Serialize(person) + Regex.Replace("a1", "[0-9]", "");

    sealed class Config
    {
        public string Name { get; set; } = "";
        public int[] Numbers { get; init; } = [];
        public Dictionary<string, List<Config>> Others { get; set; } = [];
        public DayOfWeek? Day { get; set; }
        public (int, JsonElement) Pair;
        [System.Text.Json.Serialization.JsonIgnore]
        public UnityEngine.GameObject? Shown { get; set; }
        internal UnityEngine.GameObject? Hidden;
    }

    static Config? Load(string text) => JsonSerializer.Deserialize<Config>(text, new JsonSerializerOptions { WriteIndented = true });

    static string Anonymous(string name) =>
        JsonSerializer.Serialize(new { name, list = new[] { 1, 2 } }) + JsonSerializer.Serialize(new List<Config>());

    static int Errors(Dictionary<string, Speed> speeds)
    {
        try
        {
            return speeds.TryGetValue("x", out var speed) ? (int)speed : int.Parse("x");
        }
        catch (FormatException error) when (error.Message.Length > 3)
        {
            throw new InvalidOperationException("no number", error);
        }
        catch (Exception)
        {
            lock (speeds) speeds.Clear();
            return -1;
        }
    }

    static int Grid(int[,] grid)
    {
        grid[1, 2] += 3;
        int sum = 0;
        foreach (int cell in grid) sum += cell;
        return sum + grid.GetLength(0) + new string[2, 2] { { "a", "b" }, { "c", "d" } }[0, 1].Length;
    }

    static bool SameType(object a, MenuManager b) =>
        a.GetType() == typeof(string) || a is MenuManager menu && menu == b || a.Equals(b);
}

struct Comparer : IComparer<Square>, IEquatable<Comparer>
{
    public int Compare(Square a, Square b) => a.Size.CompareTo(b.Size);
    public readonly bool Equals(Comparer other) => true;
    public override readonly bool Equals(object? other) => other is Comparer comparer && Equals(comparer);
    public override readonly int GetHashCode() => base.GetHashCode();
    public static bool operator ==(Comparer a, Comparer b) => a.Equals(b);
    public static bool operator !=(Comparer a, Comparer b) => !(a == b);
}

ref struct Reader(ReadOnlySpan<char> rest)
{
    ReadOnlySpan<char> rest = rest;

    public bool Next(out ReadOnlySpan<char> word)
    {
        int end = rest.IndexOf(' ');
        word = end < 0 ? rest : rest[..end];
        rest = end < 0 ? default : rest[(end + 1)..];
        return !word.IsEmpty;
    }
}
