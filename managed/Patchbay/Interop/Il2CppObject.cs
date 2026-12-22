using System.Diagnostics.CodeAnalysis;
using Patchbay.Internal;

namespace Patchbay.Interop;

/// <summary>
/// The address of a game object. It has a type of its own so that the constructor taking it never
/// clashes with a constructor of the game.
/// </summary>
/// <param name="value">Address of the object.</param>
public readonly struct ObjectPointer(nint value)
{
    /// <summary>Address of the object, zero for null.</summary>
    public nint Value { get; } = value;
}

/// <summary>
/// An object of the game; the game's <c>System.Object</c>. It keeps the game object in memory for
/// as long as the C# object exists. Two C# objects are equal if they stand for the same game object.
/// </summary>
/// <remarks>
/// A Unity object that was destroyed still exists as an empty shell. Compare such objects with
/// <c>null</c> as in any Unity script; the operator of <c>UnityEngine.Object</c> takes care of it.
/// </remarks>
public unsafe class Il2CppObject
{
    internal nint Address { get; private set; }
    readonly nint handle;

    /// <summary>Wraps an existing object. Generated code calls this; mods rarely need it.</summary>
    /// <param name="pointer">The object, not null.</param>
    public Il2CppObject(ObjectPointer pointer)
    {
        GameThread.Check();
        if (pointer.Value == 0) throw new ArgumentNullException(nameof(pointer));
        Address = pointer.Value;
        handle = Il2Cpp.HandleNew(Address, 0);
    }

    /// <summary>Lets the game free its object once nothing else uses it.</summary>
    ~Il2CppObject()
    {
        if (handle != 0) DeadHandles.Add(handle);
        // Whoever brings the C# object back to life must not get the memory of the next game object.
        Address = 0;
    }

    /// <summary>Address of the object in the game's memory.</summary>
    public nint Pointer => Address;

    /// <summary>Full name of the object's real class, which may be derived from the C# type at hand.</summary>
    public string TypeName => Il2Cpp.ClassName(Il2Cpp.ClassOfObject(Address));

    /// <summary>Whether the object is a <typeparamref name="T"/> in the game. Works for interfaces too.</summary>
    /// <typeparam name="T">A type from <c>StageTour.dll</c>.</typeparam>
    public bool Is<T>() where T : Il2CppObject
    {
        GameThread.Check();
        return Il2Cpp.ClassIsAssignableFrom(GameClass<T>.Info.Pointer, Il2Cpp.ClassOfObject(Address)) != 0;
    }

    /// <summary>The same object seen as <typeparamref name="T"/>, or null if it is something else.</summary>
    /// <typeparam name="T">A type from <c>StageTour.dll</c>.</typeparam>
    public T? As<T>() where T : Il2CppObject => this as T ?? (Is<T>() ? Proxy<T>.Of(Address) : null);

    /// <summary>The same object seen as <typeparamref name="T"/>.</summary>
    /// <typeparam name="T">A type from <c>StageTour.dll</c>.</typeparam>
    /// <exception cref="InvalidCastException">The object is something else.</exception>
    public T Cast<T>() where T : Il2CppObject =>
        As<T>() ?? throw new InvalidCastException($"The object is a {TypeName}, not a {typeof(T).Name}.");

    /// <summary>
    /// Turns a C# value into an object, for game methods that take <c>object</c>.
    /// </summary>
    /// <typeparam name="T">A number, an enum, a string or a type from <c>StageTour.dll</c>.</typeparam>
    /// <param name="value">The value to box.</param>
    [return: NotNullIfNotNull(nameof(value))]
    public static Il2CppObject? Box<T>(T value)
    {
        GameThread.Check();
        if (value is null) return null;
        if (value is Il2CppObject existing) return existing;
        nint argument = Marshaller<T>.Argument(ref value);
        nint box = value is string ? argument : Il2Cpp.ValueBox(GameClass<T>.Info.Pointer, (void*)argument);
        return box == 0 ? null : new Il2CppObject(new ObjectPointer(box));
    }

    /// <summary>Reads the value inside an object that came as <c>object</c>.</summary>
    /// <typeparam name="T">A number, an enum, a struct or a string, exactly as it was boxed.</typeparam>
    /// <exception cref="InvalidCastException">The object holds something else.</exception>
    public T Unbox<T>()
    {
        GameThread.Check();
        var type = GameClass<T>.Info;
        if (Il2Cpp.ClassOfObject(Address) != type.Pointer)
            throw new InvalidCastException($"The object is a {TypeName}, not a {type.Name}.");
        if (type.IsValueType) return Marshaller<T>.Read((void*)(Address + Il2Cpp.Layout.Header));
        nint address = Address;
        return Marshaller<T>.Read(&address);
    }

    /// <summary>Whether both stand for the same game object.</summary>
    /// <param name="left">One object.</param>
    /// <param name="right">Another object.</param>
    public static bool operator ==(Il2CppObject? left, Il2CppObject? right) =>
        ReferenceEquals(left, right) || (left is not null && right is not null && left.Address == right.Address);

    /// <summary>Whether the two stand for different game objects.</summary>
    /// <param name="left">One object.</param>
    /// <param name="right">Another object.</param>
    public static bool operator !=(Il2CppObject? left, Il2CppObject? right) => !(left == right);

    /// <inheritdoc/>
    public override bool Equals(object? other) => other is Il2CppObject wrapper && this == wrapper;

    /// <inheritdoc/>
    public override int GetHashCode() => Address.GetHashCode();

    /// <summary>What the game's own <c>ToString</c> returns.</summary>
    public override string ToString()
    {
        if (!GameThread.MayUseGame) return $"{GetType().Name} at 0x{Address:x}";
        try
        {
            nint text = 0;
            ToStringMethod.Invoke(Address, null, &text);
            return text == 0 ? "" : Il2Cpp.ReadString(text);
        }
        catch (Il2CppException)
        {
            return TypeName;
        }
    }

    [field: AllowNull]
    static GameMethod ToStringMethod => field ??= GameClass<Il2CppObject>.Info.FindMethod("ToString", 0);
}

/// <summary>
/// A struct of the game that contains references. C# holds its own copy, but like every class:
/// assigning the variable does not copy it again, and changing a copy you got from a field or
/// property does not change the original until you store it back.
/// </summary>
/// <param name="pointer">The boxed struct.</param>
public class Il2CppStruct(ObjectPointer pointer) : Il2CppObject(pointer)
{
    /// <summary>Address of the value inside the box.</summary>
    internal nint Data => Address + Il2Cpp.Layout.Header;
}
