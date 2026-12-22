using System.Runtime.CompilerServices;
using Patchbay.Internal;

namespace Patchbay.Interop;

/// <summary>
/// One call of a game method. Generated code uses it in this order: <see cref="Begin"/>,
/// <see cref="Self"/> or <see cref="TypeArg"/> if needed, one <see cref="Arg"/> or
/// <see cref="Ref"/> per parameter, <see cref="Invoke"/>, <see cref="Result"/>.
/// </summary>
/// <remarks>
/// Everything lives on the stack. That matters: the game's collector looks for references there,
/// so a string created for an argument survives until the call is over.
/// </remarks>
public unsafe ref struct GameCall
{
    /// <summary>Most parameters a method may have. Two methods in the game have more.</summary>
    public const int MaxArguments = 32;

    const int InlineResult = 64;

    [InlineArray(MaxArguments)]
    struct Arguments
    {
        nint first;
    }

    [InlineArray(InlineResult / sizeof(ulong))]
    struct ResultBuffer
    {
        ulong first;
    }

    GameMethod method;
    OpenMethod? open;
    nint self, largeResult;
    int count;
    Arguments arguments;
#pragma warning disable CS0649 // Only the game writes to it.
    ResultBuffer result;
#pragma warning restore CS0649

    /// <summary>Starts a call.</summary>
    /// <typeparam name="TDeclaring">The type that declares the method.</typeparam>
    /// <param name="index">Position of the method in that type.</param>
    /// <param name="instance">The object, or null for static methods and before <see cref="Self"/>.</param>
    public void Begin<TDeclaring>(int index, Il2CppObject? instance)
    {
        GameThread.Check();
        var type = GameClass<TDeclaring>.Info;
        type.EnsureInitialized();
        method = type.Method(index);
        if (instance is not null) self = instance.Address + (type.IsValueType ? Il2Cpp.Layout.Header : 0);
    }

    /// <summary>Uses a real C# struct as the object. The method may change it.</summary>
    /// <typeparam name="TSelf">The struct.</typeparam>
    /// <param name="slot">A local variable holding a copy of the struct.</param>
    public void Self<TSelf>(ref RefSlot<TSelf> slot) => self = slot.Address;

    /// <summary>Adds a type argument of a generic method.</summary>
    /// <typeparam name="T">The type argument.</typeparam>
    public void TypeArg<T>() => open = (open ?? method.Open).With(typeof(T));

    /// <summary>Adds an argument passed by value.</summary>
    /// <typeparam name="T">Type of the parameter.</typeparam>
    /// <param name="value">A local variable or parameter that stays in place until the call is over.</param>
    public void Arg<T>(ref T value) => Add(Marshaller<T>.Argument(ref value));

    /// <summary>Adds an argument for a <c>ref</c>, <c>in</c> or <c>out</c> parameter.</summary>
    /// <typeparam name="T">Type of the parameter.</typeparam>
    /// <param name="slot">A local variable that stays in place until the call is over.</param>
    public void Ref<T>(ref RefSlot<T> slot) => Add(slot.Address);

    void Add(nint argument)
    {
        if (count == MaxArguments)
            throw new NotSupportedException($"{method} has more than {MaxArguments} parameters, which Patchbay cannot pass.");
        arguments[count++] = argument;
    }

    /// <summary>Runs the method.</summary>
    /// <exception cref="Il2CppException">The game's code threw an exception.</exception>
    public void Invoke()
    {
        var target = open is null ? method : open.Closed;
        var signature = target.Signature;
        for (ulong rest = signature.Pointers; rest != 0; rest &= rest - 1)
        {
            ref nint argument = ref arguments[(int)ulong.TrailingZeroCount(rest)];
            argument = *(nint*)argument;
        }
        var list = (nint*)Unsafe.AsPointer(ref arguments);
        if (signature.Result.Size <= InlineResult)
        {
            target.Invoke(self, list, Unsafe.AsPointer(ref result));
            return;
        }
        // Large results move into a game object right away: they may contain references, and the
        // collector would not find those anywhere but on the stack or in its own memory.
        byte* buffer = stackalloc byte[signature.Result.Size];
        target.Invoke(self, list, buffer);
        largeResult = Il2Cpp.ObjectNew(signature.Result.Class);
        Il2Cpp.CopyStruct(buffer, (void*)(largeResult + Il2Cpp.Layout.Header), signature.Result.Size);
    }

    /// <summary>What the method returned.</summary>
    /// <typeparam name="T">The return type.</typeparam>
    public T Result<T>() => Marshaller<T>.Read(largeResult == 0
        ? Unsafe.AsPointer(ref result)
        : (void*)(largeResult + Il2Cpp.Layout.Header));
}

/// <summary>
/// A copy of a value that the game may change through a <c>ref</c>, <c>in</c> or <c>out</c>
/// parameter. The C# variable itself may be a field of an object that .NET moves around, so the
/// game never gets its address.
/// </summary>
/// <typeparam name="T">Type of the value.</typeparam>
public unsafe struct RefSlot<T>
{
    T value;
    nint reference;

    /// <summary>Copies the variable into the slot, before the call.</summary>
    /// <param name="from">The C# variable.</param>
    public void Load(ref T from)
    {
        if (RuntimeHelpers.IsReferenceOrContainsReferences<T>()) reference = Marshaller<T>.ToSlot(from);
        else value = from;
    }

    /// <summary>Copies the slot back into the variable, after the call.</summary>
    /// <param name="to">The C# variable.</param>
    public void Store(ref T to) =>
        to = RuntimeHelpers.IsReferenceOrContainsReferences<T>() ? Marshaller<T>.FromSlot(reference) : value;

    internal nint Address => RuntimeHelpers.IsReferenceOrContainsReferences<T>()
        ? Marshaller<T>.SlotAddress(ref Unsafe.AsRef(in reference))
        : (nint)Unsafe.AsPointer(ref Unsafe.AsRef(in value));
}

/// <summary>Creates game objects.</summary>
public static unsafe class GameObjects
{
    /// <summary>
    /// Allocates an empty object. Its constructor has to be called next, except for structs, which
    /// are ready to use.
    /// </summary>
    /// <typeparam name="T">The type to create.</typeparam>
    public static ObjectPointer New<T>()
    {
        GameThread.Check();
        var type = GameClass<T>.Info;
        type.EnsureInitialized();
        return new ObjectPointer(Il2Cpp.ObjectNew(type.Pointer));
    }
}

/// <summary>Reads and writes fields of game objects.</summary>
public static unsafe class GameField
{
    /// <summary>Reads a field of an object.</summary>
    /// <typeparam name="TDeclaring">The type that declares the field.</typeparam>
    /// <typeparam name="T">Type of the field.</typeparam>
    /// <param name="self">The object.</param>
    /// <param name="field">Position of the field in the declaring type.</param>
    public static T Get<TDeclaring, T>(Il2CppObject self, int field)
    {
        GameThread.Check();
        return Marshaller<T>.Read((void*)(self.Address + GameClass<TDeclaring>.Info.Field(field).Offset));
    }

    /// <summary>Changes a field of an object.</summary>
    /// <typeparam name="TDeclaring">The type that declares the field.</typeparam>
    /// <typeparam name="T">Type of the field.</typeparam>
    /// <param name="self">The object.</param>
    /// <param name="field">Position of the field in the declaring type.</param>
    /// <param name="value">The new value.</param>
    public static void Set<TDeclaring, T>(Il2CppObject self, int field, T value)
    {
        GameThread.Check();
        Marshaller<T>.Write((void*)(self.Address + GameClass<TDeclaring>.Info.Field(field).Offset), value);
    }

    /// <summary>Reads a static field.</summary>
    /// <typeparam name="TDeclaring">The type that declares the field.</typeparam>
    /// <typeparam name="T">Type of the field.</typeparam>
    /// <param name="field">Position of the field in the declaring type.</param>
    public static T GetStatic<TDeclaring, T>(int field)
    {
        var info = Static<TDeclaring>(field);
        byte* buffer = stackalloc byte[info.Size];
        Il2Cpp.FieldStaticGet(info.Info, buffer);
        return Marshaller<T>.Read(buffer);
    }

    /// <summary>Changes a static field.</summary>
    /// <typeparam name="TDeclaring">The type that declares the field.</typeparam>
    /// <typeparam name="T">Type of the field.</typeparam>
    /// <param name="field">Position of the field in the declaring type.</param>
    /// <param name="value">The new value.</param>
    public static void SetStatic<TDeclaring, T>(int field, T value)
    {
        var info = Static<TDeclaring>(field);
        nint argument = Marshaller<T>.Argument(ref value);
        Il2Cpp.FieldStaticSet(info.Info, (void*)(info.IsPointer ? *(nint*)argument : argument));
    }

    // Through IL2CPP instead of a cached address, because a static field may be one per thread.
    static GameFieldInfo Static<TDeclaring>(int field)
    {
        GameThread.Check();
        var type = GameClass<TDeclaring>.Info;
        type.EnsureInitialized();
        return type.Field(field);
    }
}
