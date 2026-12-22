using System.Collections;
using System.Diagnostics.CodeAnalysis;
using System.Runtime.CompilerServices;
using Patchbay.Internal;

namespace Patchbay.Interop;

/// <summary>An array of the game, <c>T[]</c>. Changing an element changes the game's array.</summary>
/// <typeparam name="T">Type of the elements.</typeparam>
public sealed unsafe class Il2CppArray<T> : Il2CppObject, IReadOnlyList<T>
{
    // Structs with references are stored whole, everything else that is no plain value as a reference.
    static readonly int Stride =
        !RuntimeHelpers.IsReferenceOrContainsReferences<T>() ? Unsafe.SizeOf<T>()
        : typeof(Il2CppStruct).IsAssignableFrom(typeof(T)) ? GameClass<T>.Info.ValueSize
        : sizeof(nint);

    /// <summary>Wraps an existing array.</summary>
    /// <param name="pointer">The array, not null.</param>
    public Il2CppArray(ObjectPointer pointer) : base(pointer) { }

    /// <summary>Creates an array whose elements are zero or null.</summary>
    /// <param name="length">Number of elements.</param>
    public Il2CppArray(int length) : base(New(length)) { }

    /// <summary>Creates a copy of a C# array.</summary>
    /// <param name="values">The elements.</param>
    public Il2CppArray(ReadOnlySpan<T> values) : base(New(values.Length))
    {
        for (int i = 0; i < values.Length; i++) Marshaller<T>.Write(Element(i), values[i]);
    }

    /// <summary>Number of elements.</summary>
    public int Length => (int)*(nint*)(Address + Il2Cpp.Layout.ArrayLength);

    int IReadOnlyCollection<T>.Count => Length;

    /// <summary>An element of the array.</summary>
    /// <param name="index">Position, from zero.</param>
    public T this[int index]
    {
        get
        {
            GameThread.Check();
            return Marshaller<T>.Read(Element(index));
        }
        set
        {
            GameThread.Check();
            Marshaller<T>.Write(Element(index), value);
        }
    }

    /// <summary>
    /// The elements as they are in the game's memory, for fast work on many numbers. Use it only
    /// while the array object is alive.
    /// </summary>
    /// <exception cref="NotSupportedException">The elements contain references.</exception>
    public Span<T> AsSpan()
    {
        GameThread.Check();
        return RuntimeHelpers.IsReferenceOrContainsReferences<T>()
            ? throw new NotSupportedException($"An array of {typeof(T).Name} has no span, because its elements are references. Use the indexer.")
            : new Span<T>((void*)(Address + Il2Cpp.Layout.ArrayData), Length);
    }

    /// <summary>Copies the elements into a C# array.</summary>
    public T[] ToArray()
    {
        var copy = new T[Length];
        for (int i = 0; i < copy.Length; i++) copy[i] = this[i];
        return copy;
    }

    /// <inheritdoc/>
    public IEnumerator<T> GetEnumerator()
    {
        for (int i = 0; i < Length; i++) yield return this[i];
    }

    IEnumerator IEnumerable.GetEnumerator() => GetEnumerator();

    /// <summary>Copies a C# array into the game.</summary>
    /// <param name="values">The elements, or null.</param>
    [return: NotNullIfNotNull(nameof(values))]
    public static implicit operator Il2CppArray<T>?(T[]? values) => values is null ? null : new Il2CppArray<T>(values);

    void* Element(int index) => (uint)index < (uint)Length
        ? (byte*)Address + Il2Cpp.Layout.ArrayData + (nint)index * Stride
        : throw new IndexOutOfRangeException($"Index {index} is outside of the array, which has {Length} elements.");

    static ObjectPointer New(int length)
    {
        GameThread.Check();
        ArgumentOutOfRangeException.ThrowIfNegative(length);
        return new ObjectPointer(Il2Cpp.ArrayNew(GameClass<T>.Info.Pointer, (nuint)length));
    }
}
