using System.Collections.Concurrent;
using System.Diagnostics.CodeAnalysis;
using System.Reflection;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using Patchbay.Interop;

namespace Patchbay.Internal;

/// <summary>A field of a game class.</summary>
/// <param name="Info">The <c>FieldInfo*</c>.</param>
/// <param name="Offset">From the start of the object. For structs this includes the object header.</param>
/// <param name="Size">Bytes one value takes in memory.</param>
/// <param name="IsPointer">Raw pointers are handed to IL2CPP as they are, all other values by address.</param>
internal sealed record GameFieldInfo(nint Info, int Offset, int Size, bool IsPointer);

/// <summary>One IL2CPP class, found from the C# type that stands for it.</summary>
internal sealed unsafe class GameClass
{
    static readonly ConcurrentDictionary<Type, GameClass> Known = new();
    static readonly Lazy<nint[]> Images = new(Il2Cpp.Images);

    public readonly nint Pointer;
    public readonly bool IsValueType;
    GameMethod[]? methods;
    GameFieldInfo[]? fields;
    int valueSize = -1;
    volatile bool initialized;

    public GameClass(nint pointer)
    {
        Pointer = pointer;
        IsValueType = Il2Cpp.ClassIsValueType(pointer) != 0;
    }

    public string Name => Il2Cpp.ClassName(Pointer);

    /// <summary>Bytes of a struct value itself, without the object header.</summary>
    public int ValueSize => valueSize >= 0 ? valueSize : valueSize = ReadValueSize(Pointer);

    /// <summary>In the order the game index uses.</summary>
    public GameMethod[] Methods => methods ??= ReadMethods();

    public GameFieldInfo[] Fields => fields ??= ReadFields();

    public GameMethod Method(int index) =>
        (uint)index < (uint)Methods.Length ? Methods[index] : throw Outdated($"method {index}");

    public GameFieldInfo Field(int index) =>
        (uint)index < (uint)Fields.Length ? Fields[index] : throw Outdated($"field {index}");

    /// <summary>The only method with this name and number of parameters, for the few the runtime itself needs.</summary>
    public GameMethod FindMethod(string name, int parameters) =>
        Methods.Single(method => method.Name == name && method.ParameterCount == parameters);

    /// <summary>Offset of a field the runtime itself needs, from the start of the object.</summary>
    public int FieldOffset(string name)
    {
        nint text = Marshal.StringToCoTaskMemUTF8(name);
        nint field = Il2Cpp.ClassGetFieldFromName(Pointer, (byte*)text);
        Marshal.FreeCoTaskMem(text);
        return field != 0 ? (int)Il2Cpp.FieldGetOffset(field) : throw new TypeLoadException($"{Name} has no field {name}");
    }

    /// <summary>
    /// The game runs static constructors where a static member is used, not inside of it. Calls
    /// from outside have to do the same.
    /// </summary>
    [MethodImpl(MethodImplOptions.AggressiveInlining)]
    public void EnsureInitialized()
    {
        if (!initialized) Initialize();
    }

    void Initialize()
    {
        Il2Cpp.InitializeClass(Pointer);
        initialized = true;
    }

    public static GameClass Of(Type type) => Known.TryGetValue(type, out var known) ? known : Known.GetOrAdd(type, Create);

    static GameClass Create(Type type)
    {
        var result = new GameClass(Find(type));
        if (type.IsValueType && !type.IsGenericTypeDefinition && RuntimeHelpers.SizeOf(type.TypeHandle) != result.ValueSize)
            throw new InvalidOperationException(
                $"{type} has {RuntimeHelpers.SizeOf(type.TypeHandle)} bytes, but {result.Name} has {result.ValueSize} in this game. Generate StageTour.dll again.");
        return result;
    }

    static nint Find(Type type)
    {
        if (Nullable.GetUnderlyingType(type) is { } value) return Close(Base("System", "Nullable`1"), [value]);
        if (type == typeof(Il2CppObject)) return Base("System", "Object");
        if (type == typeof(string)) return Base("System", "String");
        if (type.IsPrimitive) return Base("System", type.Name);
        if (type.IsGenericType && type.GetGenericTypeDefinition() == typeof(Il2CppArray<>))
            return Il2Cpp.ArrayClassGet(Of(type.GenericTypeArguments[0]).Pointer, 1);
        if (type.GetCustomAttribute<GameTypeAttribute>(inherit: false) is not { } position)
            throw new NotSupportedException($"{type} is not a type of the game, so it cannot be used in a call to the game.");

        nint definition = Il2Cpp.ImageGetClass(Images.Value[position.Assembly], (nuint)position.Index);
        return type.IsGenericType && !type.IsGenericTypeDefinition ? Close(definition, type.GenericTypeArguments) : definition;
    }

    /// <summary>A class of the game's own base library.</summary>
    public static nint Base(string space, string name) =>
        Il2Cpp.FindClass(Il2Cpp.GetCorlib(), space, name) is var found and not 0
            ? found
            : throw new TypeLoadException($"the game has no {space}.{name}");

    static nint Close(nint definition, Type[] arguments)
    {
        nint result = GameReflection.CloseType(definition, Array.ConvertAll(arguments, type => Of(type).Pointer));
        return result != 0
            ? result
            : throw new TypeLoadException($"the game cannot build {Il2Cpp.ClassName(definition)} for {string.Join(", ", (object[])arguments)}");
    }

    GameMethod[] ReadMethods()
    {
        var found = new List<GameMethod>();
        nint iterator = 0;
        while (Il2Cpp.ClassGetMethods(Pointer, &iterator) is var method and not 0) found.Add(new GameMethod(this, method));
        return [.. found];
    }

    GameFieldInfo[] ReadFields()
    {
        var found = new List<GameFieldInfo>();
        nint iterator = 0;
        while (Il2Cpp.ClassGetFields(Pointer, &iterator) is var field and not 0)
        {
            var type = new GameTypeInfo(Il2Cpp.FieldGetType(field));
            found.Add(new GameFieldInfo(field, (int)Il2Cpp.FieldGetOffset(field), type.Size, type.IsPointer));
        }
        return [.. found];
    }

    public static int ReadValueSize(nint type)
    {
        // Asking for the fields makes IL2CPP work out the layout of a generic struct first.
        nint iterator = 0;
        Il2Cpp.ClassGetFields(type, &iterator);
        uint alignment;
        return Il2Cpp.ClassValueSize(type, &alignment);
    }

    InvalidOperationException Outdated(string member) =>
        new($"{Name} has no {member}. StageTour.dll does not belong to this version of the game; generate it again.");
}

/// <summary>Answers <c>GameClass.Of(typeof(T))</c> without a lookup.</summary>
internal static class GameClass<T>
{
    static GameClass? known;

    public static GameClass Info
    {
        [MethodImpl(MethodImplOptions.AggressiveInlining)]
        get => known ?? Find();
    }

    // Not a static constructor: if it failed once, the message would be lost for all later calls.
    static GameClass Find() => known = GameClass.Of(typeof(T));
}

/// <summary>What has to be known about the type of a parameter, result or field to pass it on.</summary>
internal readonly unsafe struct GameTypeInfo
{
    public readonly nint Class;
    public readonly bool IsVoid, IsByRef, IsPointer, IsFloat, IsValueType;
    /// <summary>Bytes in memory: 8 for references and pointers, 0 for void.</summary>
    public readonly int Size;

    public GameTypeInfo(nint type)
    {
        int code = Il2Cpp.TypeGetType(type);
        IsByRef = Il2Cpp.TypeIsByRef(type) != 0;
        IsVoid = code == Il2Cpp.TypeCode.Void && !IsByRef;
        IsPointer = code is Il2Cpp.TypeCode.Pointer or Il2Cpp.TypeCode.FunctionPointer && !IsByRef;
        IsFloat = code is Il2Cpp.TypeCode.Single or Il2Cpp.TypeCode.Double && !IsByRef;
        Class = Il2Cpp.ClassFromType(type);
        IsValueType = !IsVoid && !IsPointer && Il2Cpp.ClassIsValueType(Class) != 0;
        Size = IsVoid ? 0 : IsValueType && !IsByRef ? GameClass.ReadValueSize(Class) : sizeof(nint);
    }
}

/// <summary>
/// Closed generic types and methods. No exported function builds them, so this asks the game's
/// own <c>System.Type</c> and <c>MethodInfo</c>, which also covers combinations the game never uses.
/// </summary>
internal static unsafe class GameReflection
{
    [field: AllowNull]
    static GameMethod MakeGenericType => field ??= new GameClass(GameClass.Base("System", "Type")).FindMethod("MakeGenericType", 1);

    [field: AllowNull]
    static GameMethod MakeGenericMethod =>
        field ??= new GameClass(GameClass.Base("System.Reflection", "MethodInfo")).FindMethod("MakeGenericMethod", 1);

    public static nint CloseType(nint definition, nint[] arguments)
    {
        nint closed = Run(MakeGenericType, TypeObject(definition), arguments);
        return closed == 0 ? 0 : Il2Cpp.ClassFromSystemType(closed);
    }

    public static nint CloseMethod(nint definition, nint declaring, nint[] arguments)
    {
        nint closed = Run(MakeGenericMethod, Il2Cpp.MethodGetObject(definition, declaring), arguments);
        return closed == 0 ? 0 : Il2Cpp.MethodFromReflection(closed);
    }

    static nint Run(GameMethod method, nint self, nint[] arguments)
    {
        nint types = Il2Cpp.ArrayNew(GameClass.Base("System", "Type"), (nuint)arguments.Length);
        for (int i = 0; i < arguments.Length; i++)
            Il2Cpp.SetReference(types, (nint*)(types + Il2Cpp.Layout.ArrayData) + i, TypeObject(arguments[i]));
        nint result = 0;
        method.Invoke(self, &types, &result);
        return result;
    }

    static nint TypeObject(nint type) => Il2Cpp.TypeGetObject(Il2Cpp.ClassGetType(type));
}
