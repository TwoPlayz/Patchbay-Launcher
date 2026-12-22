using System.Reflection;
using System.Reflection.Emit;
using Patchbay.Interop;

namespace Patchbay.Internal;

/// <summary>Where a value is found in a list of 8-byte slots.</summary>
/// <param name="Index">The slot.</param>
/// <param name="Indirect">The slot holds the value's address instead of the value.</param>
internal readonly record struct Slot(int Index, bool Indirect);

/// <summary>
/// How the native function of a method takes its arguments. These are the Windows x64 rules
/// applied to what IL2CPP generates: a function with the object first and the
/// <c>MethodInfo*</c> last.
/// </summary>
internal sealed class NativeLayout
{
    /// <summary>All slots including the object, a hidden result address and the <c>MethodInfo*</c>.</summary>
    public readonly int SlotCount;
    /// <summary>Slot n holds a <c>float</c> or <c>double</c>, which travel in other registers.</summary>
    public readonly bool[] IsFloat;
    public readonly Slot? Self;
    public readonly Slot[] Parameters;
    public readonly GameTypeInfo Result;
    /// <summary>The caller provides memory for the result and passes its address in slot 0.</summary>
    public readonly bool HiddenResult;

    public NativeLayout(GameMethod method)
    {
        var floats = new List<bool>();
        Result = method.Signature.Result;
        HiddenResult = Result.IsValueType && !Result.IsByRef && !FitsRegister(Result.Size);
        if (HiddenResult) floats.Add(false);
        if (!method.IsStatic)
        {
            // Methods of a struct get the address of the bare value.
            Self = new Slot(floats.Count, method.Class.IsValueType);
            floats.Add(false);
        }
        Parameters = new Slot[method.ParameterCount];
        for (int i = 0; i < Parameters.Length; i++)
        {
            var type = method.Parameter(i);
            Parameters[i] = new Slot(floats.Count, type.IsByRef || (type.IsValueType && !FitsRegister(type.Size)));
            floats.Add(type.IsFloat);
        }
        floats.Add(false);
        IsFloat = [.. floats];
        SlotCount = IsFloat.Length;
    }

    static bool FitsRegister(int size) => size is 1 or 2 or 4 or 8;
}

/// <summary>Decides whether a C# type is the right one for a parameter of the game.</summary>
internal static unsafe class SignatureMatch
{
    public enum Fit
    {
        No,
        /// <summary>The C# type also stands for other game types, such as every <c>object</c>.</summary>
        Loose,
        Exact,
    }

    public static Fit Compare(Type type, nint gameType)
    {
        var game = new GameTypeInfo(gameType);
        if (type.IsByRef != game.IsByRef) return Fit.No;
        if (type.IsByRef) type = type.GetElementType()!;
        if (type == typeof(void) || game.IsVoid) return type == typeof(void) && game.IsVoid ? Fit.Exact : Fit.No;
        bool pointer = Il2Cpp.TypeGetType(gameType) is Il2Cpp.TypeCode.Pointer or Il2Cpp.TypeCode.FunctionPointer;
        if (type == typeof(nint) && pointer) return Fit.Loose;
        if (GameClass.Of(type).Pointer == game.Class) return Fit.Exact;
        return type == typeof(Il2CppObject) && !game.IsValueType && !pointer ? Fit.Loose : Fit.No;
    }

    /// <summary>
    /// The method of the game that a method of <c>StageTour.dll</c> calls, found by its original
    /// name and its signature. Null if there is none, or more than one that fits equally well.
    /// </summary>
    public static GameMethod? Find(GameClass type, MethodBase method)
    {
        string name = method.GetCustomAttribute<OriginalNameAttribute>()?.Name ?? method.Name;
        var parameters = method.GetParameters();
        var result = method is MethodInfo { ReturnType: var returned } ? returned : typeof(void);
        var best = Fit.Loose;
        var found = new List<GameMethod>();
        foreach (var candidate in type.Methods)
        {
            if (candidate.ParameterCount != parameters.Length || candidate.IsStatic != method.IsStatic || candidate.Name != name) continue;
            var fit = Compare(result, Il2Cpp.MethodGetReturnType(candidate.Info));
            for (int i = 0; i < parameters.Length && fit != Fit.No; i++)
                fit = (Fit)Math.Min((int)fit, (int)Compare(parameters[i].ParameterType, candidate.ParameterType(i)));
            if (fit < best) continue;
            if (fit > best) found.Clear();
            best = fit;
            found.Add(candidate);
        }
        return found is [var only] ? only : null;
    }
}

/// <summary>Emits the code that moves values between slots and C# parameters.</summary>
internal static class SlotIl
{
    /// <summary>
    /// Leaves the address of the value on the stack, or of the reference if it is an object.
    /// </summary>
    /// <param name="il">Where to emit.</param>
    /// <param name="loadSlots">Emits code that pushes the address of the first slot.</param>
    /// <param name="slot">Which slot.</param>
    public static void Locate(ILGenerator il, Action loadSlots, Slot slot)
    {
        loadSlots();
        if (slot.Index > 0)
        {
            il.Emit(OpCodes.Ldc_I4, slot.Index * sizeof(ulong));
            il.Emit(OpCodes.Add);
        }
        if (slot.Indirect) il.Emit(OpCodes.Ldind_I);
    }

    /// <summary>Replaces the address on the stack by the value.</summary>
    public static void Read(ILGenerator il, Type type)
    {
        if (type.IsValueType)
        {
            il.Emit(OpCodes.Unaligned, (byte)1);
            il.Emit(OpCodes.Ldobj, type);
        }
        else il.Emit(OpCodes.Call, Method(type, nameof(Marshaller<int>.Read)));
    }

    /// <summary>Stores the value on the stack at the address below it.</summary>
    public static void Write(ILGenerator il, Type type) => il.Emit(OpCodes.Call, Method(type, nameof(Marshaller<int>.Write)));

    /// <summary>
    /// Pushes the argument for a <c>ref</c> parameter. The C# code changes a plain value right where
    /// the game keeps it. A reference needs a local variable; the returned action emits what
    /// stores it afterwards.
    /// </summary>
    public static Action PushReference(ILGenerator il, Type type, Action locate)
    {
        locate();
        if (type.IsValueType) return static () => { };
        var before = il.DeclareLocal(type);
        var after = il.DeclareLocal(type);
        Read(il, type);
        il.Emit(OpCodes.Dup);
        il.Emit(OpCodes.Stloc, before);
        il.Emit(OpCodes.Stloc, after);
        il.Emit(OpCodes.Ldloca, after);
        return () =>
        {
            locate();
            il.Emit(OpCodes.Ldloc, before);
            il.Emit(OpCodes.Ldloc, after);
            il.Emit(OpCodes.Call, Method(type, nameof(Marshaller<int>.WriteBack)));
        };
    }

    static MethodInfo Method(Type type, string name) => typeof(Marshaller<>).MakeGenericType(type).GetMethod(name)!;
}
