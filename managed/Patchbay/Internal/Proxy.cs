using System.Reflection;
using System.Reflection.Emit;
using Patchbay.Interop;

namespace Patchbay.Internal;

/// <summary>Creates the C# objects that stand for game objects.</summary>
internal static class Proxy<T> where T : Il2CppObject
{
    static Func<ObjectPointer, T>? create;

    /// <summary>Calls the generated constructor that takes an <see cref="ObjectPointer"/>.</summary>
    public static T Create(ObjectPointer pointer) => (create ??= Compile())(pointer);

    /// <summary>The object C# code already holds for this address if there is one, else a new one.</summary>
    public static T Of(nint address)
    {
        if (ProxyCache.Find(address) is T known) return known;
        var created = Create(new ObjectPointer(address));
        ProxyCache.Add(created);
        return created;
    }

    static Func<ObjectPointer, T> Compile()
    {
        var constructor = typeof(T).GetConstructor(
            BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic, [typeof(ObjectPointer)])
            ?? throw new MissingMethodException($"{typeof(T)} has no constructor that takes an ObjectPointer.");
        var method = new DynamicMethod("New", typeof(T), [typeof(ObjectPointer)], typeof(T).Module, skipVisibility: true);
        var il = method.GetILGenerator();
        il.Emit(OpCodes.Ldarg_0);
        il.Emit(OpCodes.Newobj, constructor);
        il.Emit(OpCodes.Ret);
        return method.CreateDelegate<Func<ObjectPointer, T>>();
    }
}

/// <summary>
/// Remembers recent C# objects by address. A patch that runs thousands of times on the same few
/// objects then does not create a new one per call. Entries are weak, and an entry that is still
/// there keeps its game object alive, so an address found here cannot belong to another object.
/// </summary>
internal static class ProxyCache
{
    const int Size = 4096;
    static readonly WeakReference<Il2CppObject>?[] Entries = new WeakReference<Il2CppObject>?[Size];

    static int Slot(nint address) => (int)((address >> 4) ^ (address >> 16)) & (Size - 1);

    public static Il2CppObject? Find(nint address) =>
        Entries[Slot(address)] is { } entry && entry.TryGetTarget(out var known) && known.Address == address ? known : null;

    public static void Add(Il2CppObject created)
    {
        ref var entry = ref Entries[Slot(created.Address)];
        if (entry is { } existing) existing.SetTarget(created);
        else entry = new WeakReference<Il2CppObject>(created);
    }
}

/// <summary>
/// Handles whose C# object is gone. The finaliser runs on a thread the game's collector does not
/// know, so the main thread gives them back once per frame.
/// </summary>
internal static unsafe class DeadHandles
{
    static readonly Lock Gate = new();
    static List<nint> waiting = [], spare = [];

    public static void Add(nint handle)
    {
        lock (Gate) waiting.Add(handle);
    }

    public static void Free()
    {
        List<nint> dead;
        lock (Gate)
        {
            if (waiting.Count == 0) return;
            dead = waiting;
            waiting = spare;
        }
        foreach (nint handle in dead) Il2Cpp.HandleFree(handle);
        dead.Clear();
        spare = dead;
    }
}
