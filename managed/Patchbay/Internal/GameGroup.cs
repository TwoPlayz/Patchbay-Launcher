using System.Reflection;
using System.Runtime.CompilerServices;

namespace Patchbay.Internal;

/// <summary>
/// A part of Patchbay.Game that is switched off alone if this version of the game lacks something
/// it needs. It looks for that when it is used for the first time.
/// </summary>
/// <param name="name">What does not work without it, for the log.</param>
/// <param name="parts">The types whose code uses the game. A function, because a type may not even load.</param>
/// <param name="frame">Runs every frame, if given.</param>
/// <param name="needs">Another group this one cannot do without. It also gets its frames first.</param>
/// <param name="numbers">
/// Values of the game's enums that the code uses, with their names. The compiler only leaves the
/// number in the code, so nothing else would notice that an update gave it another meaning.
/// </param>
internal sealed class GameGroup(string name, Func<Type[]> parts, Action? frame = null, GameGroup? needs = null, Func<(Enum Value, string Name)[]>? numbers = null)
{
    const int FailureLimit = 10;
    const BindingFlags Declared =
        BindingFlags.Static | BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic | BindingFlags.DeclaredOnly;

    public static readonly ModLog Log = new("game");

    readonly Lock gate = new();
    bool? available;
    int failures;

    public bool IsAvailable
    {
        get
        {
            lock (gate) return available ??= Start();
        }
    }

    /// <summary>Adds a handler to an event of this group and makes sure that the group runs.</summary>
    public void Listen<T>(HandlerList<T> list, T handler) where T : Delegate
    {
        list.Add(handler);
        _ = IsAvailable;
    }

    bool Start()
    {
        // The other group has said already what is missing.
        if (needs is { IsAvailable: false }) return false;
        var problems = new List<string>();
        try
        {
            var types = parts();
            foreach (var type in types) Compile(type, problems);
            foreach (var (value, valueName) in numbers?.Invoke() ?? [])
                if (!Enum.TryParse(value.GetType(), valueName, out object? now) || !value.Equals(now))
                    problems.Add($"{value.GetType().Name}.{valueName} has changed.");
            var install = GameLink.Bind(types, Log, problems);
            if (problems.Count == 0) install();
        }
        catch (Exception exception) when (exception is TypeLoadException or MissingMemberException or InvalidOperationException)
        {
            problems.Add(exception.Message);
        }
        if (problems.Count > 0)
        {
            Log.Warn($"{name} cannot be used in this version of the game: {string.Join(" ", problems.Distinct())}");
            return false;
        }
        if (frame is not null) GameLink.Frame += Frame;
        return true;
    }

    /// <summary>The compiler complains about everything the bindings no longer have, before anything runs.</summary>
    static void Compile(Type type, List<string> problems)
    {
        foreach (var method in type.GetMembers(Declared).OfType<MethodBase>())
        {
            if (method.ContainsGenericParameters || method.IsAbstract) continue;
            try
            {
                RuntimeHelpers.PrepareMethod(method.MethodHandle);
            }
            catch (Exception exception) when (exception is TypeLoadException or MissingMemberException or FileNotFoundException)
            {
                problems.Add(exception.Message);
            }
        }
        foreach (var nested in type.GetNestedTypes(Declared))
            if (!nested.ContainsGenericParameters) Compile(nested, problems);
    }

    void Frame()
    {
        try
        {
            frame!();
            failures = 0;
        }
        catch (Exception exception)
        {
            if (failures++ == 0) Log.Error($"{name} failed", exception);
            if (failures < FailureLimit) return;
            Log.Error($"{name} failed {FailureLimit} times in a row and will not work until the game is started again.");
            GameLink.Frame -= Frame;
            lock (gate) available = false;
        }
    }
}
