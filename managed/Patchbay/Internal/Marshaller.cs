using System.Runtime.CompilerServices;
using Patchbay.Interop;

namespace Patchbay.Internal;

/// <summary>
/// Moves values of one C# type between C# and the game.
///
/// Numbers, enums, structs without references and <c>T?</c> of those have the same bytes on both
/// sides and are copied. The JIT drops the other branch for them, so nothing is allocated or
/// looked up. All other types go through a <see cref="ReferenceMarshaller{T}"/>.
/// </summary>
internal static unsafe class Marshaller<T>
{
    static ReferenceMarshaller<T>? reference;

    static ReferenceMarshaller<T> Reference => reference ??= ReferenceMarshaller<T>.Create();

    /// <summary>
    /// What IL2CPP's invokers expect for one argument: the address of a value, or the reference
    /// itself. <paramref name="value"/> must stay where it is until the call is over.
    /// </summary>
    [MethodImpl(MethodImplOptions.AggressiveInlining)]
    public static nint Argument(ref T value) =>
        RuntimeHelpers.IsReferenceOrContainsReferences<T>() ? Reference.Argument(value) : (nint)Unsafe.AsPointer(ref value);

    /// <param name="location">Where the value, or the reference to the object, is stored.</param>
    [MethodImpl(MethodImplOptions.AggressiveInlining)]
    public static T Read(void* location) =>
        RuntimeHelpers.IsReferenceOrContainsReferences<T>() ? Reference.Read((nint*)location) : Unsafe.ReadUnaligned<T>(location);

    /// <summary>Stores a value where the game keeps one, telling the collector if it is a reference.</summary>
    [MethodImpl(MethodImplOptions.AggressiveInlining)]
    public static void Write(void* location, T value)
    {
        if (RuntimeHelpers.IsReferenceOrContainsReferences<T>()) Reference.Write((nint*)location, value);
        else Unsafe.WriteUnaligned(location, value);
    }

    /// <summary>Stores what a patch left in a <c>ref</c> parameter, unless it did not touch it.</summary>
    public static void WriteBack(void* location, T before, T after)
    {
        // The content of a boxed struct can change without the reference changing.
        if (!ReferenceEquals(before, after) || after is Il2CppStruct) Write(location, after);
    }

    /// <summary>Copies a value for a <c>ref</c> parameter. See <see cref="RefSlot{T}"/>.</summary>
    public static nint ToSlot(T value) => Reference.ToSlot(value);

    public static T FromSlot(nint slot) => Reference.FromSlot(slot);

    public static nint SlotAddress(ref nint slot) => Reference.SlotAddress(ref slot);
}

internal abstract unsafe class ReferenceMarshaller<T>
{
    public abstract nint Argument(T value);
    public abstract T Read(nint* location);

    public virtual void Write(nint* location, T value) => Il2Cpp.SetReference(0, location, Argument(value));

    public virtual nint ToSlot(T value) => Argument(value);

    public virtual T FromSlot(nint slot) => Read(&slot);

    public virtual nint SlotAddress(ref nint slot) => (nint)Unsafe.AsPointer(ref slot);

    public static ReferenceMarshaller<T> Create()
    {
        if (typeof(T) == typeof(string)) return (ReferenceMarshaller<T>)(object)new StringMarshaller();
        var kind = typeof(Il2CppStruct).IsAssignableFrom(typeof(T)) ? typeof(StructMarshaller<>)
            : typeof(Il2CppObject).IsAssignableFrom(typeof(T)) ? typeof(ObjectMarshaller<>)
            : throw new NotSupportedException($"{typeof(T)} cannot be passed to the game. Use a type from StageTour.dll, a number, a string or an Il2CppArray.");
        return (ReferenceMarshaller<T>)Activator.CreateInstance(kind.MakeGenericType(typeof(T)))!;
    }
}

internal sealed unsafe class StringMarshaller : ReferenceMarshaller<string?>
{
    public override nint Argument(string? value) => value is null ? 0 : Il2Cpp.NewString(value);

    public override string? Read(nint* location) => *location == 0 ? null : Il2Cpp.ReadString(*location);
}

internal sealed unsafe class ObjectMarshaller<T> : ReferenceMarshaller<T?> where T : Il2CppObject
{
    public override nint Argument(T? value) => value is null ? 0 : value.Address;

    public override T? Read(nint* location) => *location == 0 ? null : Proxy<T>.Of(*location);
}

/// <summary>Structs with references: the game wants the bare value, C# holds it in a box of its own.</summary>
internal sealed unsafe class StructMarshaller<T> : ReferenceMarshaller<T> where T : Il2CppStruct
{
    static int Size => GameClass<T>.Info.ValueSize;

    public override nint Argument(T value) => value is null
        ? throw new ArgumentNullException(null, $"{typeof(T).Name} is a struct in the game, so null is not possible. Use a new {typeof(T).Name}() instead.")
        : value.Data;

    public override T Read(nint* location) => Proxy<T>.Create(new ObjectPointer(Box(location)));

    public override void Write(nint* location, T value) => Il2Cpp.CopyStruct((void*)Argument(value), location, Size);

    // A copy, so that the game does not change a value somebody else holds as well.
    public override nint ToSlot(T value) => Box(value is null ? null : (void*)value.Data);

    public override T FromSlot(nint slot) => Proxy<T>.Create(new ObjectPointer(slot));

    public override nint SlotAddress(ref nint slot) => slot + Il2Cpp.Layout.Header;

    /// <summary>
    /// Not <c>il2cpp_value_box</c>: that one turns a <c>Nullable</c> into its value or null.
    /// </summary>
    static nint Box(void* value)
    {
        nint box = Il2Cpp.ObjectNew(GameClass<T>.Info.Pointer);
        if (value != null) Il2Cpp.CopyStruct(value, (void*)(box + Il2Cpp.Layout.Header), Size);
        return box;
    }
}
