using System.Collections.Concurrent;
using System.Runtime.CompilerServices;
using Patchbay.Interop;

namespace Patchbay.Internal;

/// <param name="Result">The return type.</param>
/// <param name="Pointers">Bit n is set if parameter n is a raw pointer, which IL2CPP's invokers take as it is.</param>
internal sealed record Signature(GameTypeInfo Result, ulong Pointers);

/// <summary>One IL2CPP method and everything needed to call it.</summary>
internal sealed unsafe class GameMethod
{
    const uint Static = 0x10, Final = 0x20, Virtual = 0x40;

    public readonly GameClass Class;
    /// <summary>The <c>MethodInfo*</c>.</summary>
    public readonly nint Info;
    public readonly int ParameterCount;
    public readonly bool IsStatic, IsGeneric;
    readonly bool isVirtual;
    readonly Target direct;
    Target? last;
    OpenMethod? open;
    Signature? signature;

    public GameMethod(GameClass type, nint info)
    {
        Class = type;
        Info = info;
        uint flags = Il2Cpp.MethodGetFlags(info, null);
        IsStatic = (flags & Static) != 0;
        IsGeneric = Il2Cpp.MethodIsGeneric(info) != 0;
        ParameterCount = (int)Il2Cpp.MethodGetParamCount(info);
        direct = new Target(info);
        // The type of a struct value is known exactly, there is nothing to look up.
        isVirtual = (flags & (Virtual | Final)) == Virtual && !type.IsValueType;
    }

    /// <summary>Read when first needed: it loads the classes of all parameters.</summary>
    public Signature Signature => signature ??= ReadSignature();

    Signature ReadSignature()
    {
        ulong pointers = 0;
        for (int i = 0; i < ParameterCount; i++)
            if (Parameter(i).IsPointer) pointers |= 1UL << i;
        return new Signature(new GameTypeInfo(Il2Cpp.MethodGetReturnType(Info)), pointers);
    }

    public string Name => Il2Cpp.Utf8(Il2Cpp.MethodGetName(Info));

    /// <summary>Address of the native function, zero if the game contains no code for this method.</summary>
    public nint Code => direct.Code;

    /// <summary>The generic definition this method belongs to, to be closed with type arguments.</summary>
    public OpenMethod Open => open ??= new OpenMethod(this, []);

    public GameTypeInfo Parameter(int index) => new(ParameterType(index));

    public nint ParameterType(int index) => Il2Cpp.MethodGetParam(Info, (uint)index);

    public override string ToString()
    {
        var parameters = Enumerable.Range(0, ParameterCount).Select(index =>
            (Il2Cpp.TypeIsByRef(ParameterType(index)) != 0 ? "ref " : "") + Il2Cpp.ClassName(Il2Cpp.ClassFromType(ParameterType(index))));
        return $"{Class.Name}.{Name}({string.Join(", ", parameters)})";
    }

    /// <summary>
    /// Calls the method the way IL2CPP's own reflection does. Values are passed by address,
    /// references as they are, and the result is written to <paramref name="result"/>.
    /// </summary>
    public void Invoke(nint self, nint* arguments, void* result)
    {
        var target = isVirtual && self != 0 ? Resolve(self) : direct;
        if (target.Code == 0) throw new MissingMethodException($"{this} has no code in the game. Unity removes methods the game never uses.");
        ulong* slots = stackalloc ulong[5];
        slots[0] = (ulong)target.Code;
        slots[1] = (ulong)target.Info;
        slots[2] = (ulong)(self + target.SelfOffset);
        slots[3] = (ulong)arguments;
        slots[4] = (ulong)result;
        CallResult outcome;
        Il2Cpp.Call(target.Invoker, slots, 5, &outcome);
        if (outcome.Exception != 0) throw new Il2CppException(outcome.Exception);
    }

    Target Resolve(nint self)
    {
        nint type = Il2Cpp.ClassOfObject(self);
        if (last is { } cached && cached.For == type) return cached;
        nint info = Il2Cpp.ObjectGetVirtualMethod(self, Info);
        // Methods of a struct expect the bare value, but a call through an interface has the box.
        bool boxed = Il2Cpp.ClassIsValueType(Il2Cpp.MethodGetClass(info)) != 0;
        return last = new Target(info, type, boxed ? Il2Cpp.Layout.Header : 0);
    }

    /// <summary>The method that really runs. Immutable, so threads can share the cached one.</summary>
    sealed class Target(nint info, nint type = 0, int selfOffset = 0)
    {
        public readonly nint For = type, Info = info;
        public readonly nint Code = *(nint*)(info + Il2Cpp.Layout.MethodCode);
        public readonly nint Invoker = *(nint*)(info + Il2Cpp.Layout.MethodInvoker);
        public readonly int SelfOffset = selfOffset;
    }
}

/// <summary>
/// A generic method with some or all of its type arguments. Calls walk from argument to argument,
/// so a repeated call costs one dictionary lookup per type argument.
/// </summary>
internal sealed class OpenMethod(GameMethod definition, Type[] arguments)
{
    readonly ConcurrentDictionary<Type, OpenMethod> next = new();
    GameMethod? closed;

    public OpenMethod With(Type argument) =>
        next.TryGetValue(argument, out var known)
            ? known
            : next.GetOrAdd(argument, new OpenMethod(definition, [.. arguments, argument]));

    public GameMethod Closed
    {
        [MethodImpl(MethodImplOptions.AggressiveInlining)]
        get => closed ??= Close();
    }

    GameMethod Close()
    {
        nint info = GameReflection.CloseMethod(
            definition.Info, definition.Class.Pointer, Array.ConvertAll(arguments, type => GameClass.Of(type).Pointer));
        return info != 0
            ? new GameMethod(definition.Class, info)
            : throw new MissingMethodException($"the game cannot build {definition} for {string.Join(", ", (object[])arguments)}");
    }
}
