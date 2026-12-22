// Stands in for the interop layer of Patchbay.dll: same shape, but calls are only recorded.

using System;
using System.Collections.Generic;
using System.Runtime.CompilerServices;

namespace Patchbay.Interop;

public readonly struct ObjectPointer(nint value)
{
    public readonly nint Value = value;
}

public class Il2CppObject(ObjectPointer pointer)
{
    public nint Pointer => pointer.Value;
}

public class Il2CppDelegate(ObjectPointer pointer) : Il2CppObject(pointer)
{
    public Delegate? Target { get; private set; }

    public static T Create<T>(Delegate target) where T : Il2CppDelegate
    {
        var created = (T)Activator.CreateInstance(typeof(T), new ObjectPointer(1))!;
        created.Target = target;
        return created;
    }
}

[AttributeUsage(AttributeTargets.All)]
public sealed class GameTypeAttribute(int assembly, int index) : Attribute
{
    public int Assembly => assembly;
    public int Index => index;
}

[AttributeUsage(AttributeTargets.All)]
public sealed class OriginalNameAttribute(string name) : Attribute
{
    public string Name => name;
}

[AttributeUsage(AttributeTargets.Assembly)]
public sealed class GameBuildAttribute(string assembly, string metadata) : Attribute
{
    public string GameAssembly => assembly;
    public string Metadata => metadata;
}

public static class Recorder
{
    public static readonly List<string> Calls = [];
    /// What the next call returns.
    public static object? Result;
}

public ref struct GameCall
{
    string text;

    public void Begin<TDeclaring>(int method, Il2CppObject? self) =>
        text = $"{typeof(TDeclaring)}#{method} on {self?.Pointer.ToString() ?? "null"}";

    public void Arg<T>(ref T value) => text += $" {typeof(T).Name}={value}";

    /// Adds one to numbers, so callers can see that a change comes back.
    public void Ref<T>(ref RefSlot<T> slot)
    {
        text += $" ref {typeof(T).Name}={slot.Value}";
        if (typeof(T) == typeof(int))
            Unsafe.As<T, int>(ref slot.Value!)++;
    }

    public readonly void Invoke() => Recorder.Calls.Add(text);
    public readonly T Result<T>() => (T)Recorder.Result!;
}

public struct RefSlot<T>
{
    internal T? Value;
    public void Load(ref T from) => Value = from;
    public readonly void Store(ref T to) => to = Value!;
}

public static class GameField
{
    static readonly Dictionary<(nint, int), object?> Fields = [];

    public static T Get<TDeclaring, T>(Il2CppObject self, int field) => (T)Fields[(self.Pointer, field)]!;
    public static void Set<TDeclaring, T>(Il2CppObject self, int field, T value) => Fields[(self.Pointer, field)] = value;
}
