using System.Reflection;
using System.Reflection.Emit;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;

namespace Patchbay.Internal;

/// <summary>
/// Native functions the game can call in place of a method, one for each combination of
/// registers. A thunk stores its arguments as 8-byte slots and calls <see cref="Callback.Enter"/>;
/// which callback is meant follows from the <c>MethodInfo*</c> in the last slot. There are few
/// combinations, so the thunks stay for the whole session.
/// </summary>
internal static unsafe class CallbackThunks
{
    static readonly Dictionary<string, nint> Known = [];
    static readonly ModuleBuilder Module = AssemblyBuilder
        .DefineDynamicAssembly(new AssemblyName("Patchbay.Callbacks"), AssemblyBuilderAccess.Run)
        .DefineDynamicModule("Patchbay.Callbacks");

    /// <summary>Address of the thunk for this signature. Callers hold the lock of <see cref="DelegateBridge"/>.</summary>
    public static nint For(NativeLayout layout)
    {
        var parameters = Array.ConvertAll(layout.IsFloat, isFloat => isFloat ? typeof(double) : typeof(long));
        var result = layout.Result.IsVoid ? typeof(void) : layout.Result.IsFloat ? typeof(double) : typeof(long);
        string name = $"{result.Name}_{string.Join('_', parameters.Select(type => type.Name))}";
        return Known.TryGetValue(name, out nint known) ? known : Known[name] = Build(name, result, parameters);
    }

    // The upper half of a register is garbage if it holds a float or a small integer. That is fine
    // as long as nobody looks at it, so every value is copied as eight bytes and read by its real type.
    static nint Build(string name, Type result, Type[] parameters)
    {
        var type = Module.DefineType(name, TypeAttributes.Public | TypeAttributes.Abstract | TypeAttributes.Sealed);
        var method = type.DefineMethod("Run", MethodAttributes.Public | MethodAttributes.Static, result, parameters);
        method.SetCustomAttribute(new CustomAttributeBuilder(
            typeof(UnmanagedCallersOnlyAttribute).GetConstructor([])!, [],
            [typeof(UnmanagedCallersOnlyAttribute).GetField(nameof(UnmanagedCallersOnlyAttribute.CallConvs))!], [new[] { typeof(CallConvCdecl) }]));

        var il = method.GetILGenerator();
        var slots = il.DeclareLocal(typeof(ulong*));
        il.Emit(OpCodes.Ldc_I4, parameters.Length * sizeof(ulong));
        il.Emit(OpCodes.Conv_U);
        il.Emit(OpCodes.Localloc);
        il.Emit(OpCodes.Stloc, slots);
        for (int i = 0; i < parameters.Length; i++)
        {
            il.Emit(OpCodes.Ldloc, slots);
            il.Emit(OpCodes.Ldc_I4, i * sizeof(ulong));
            il.Emit(OpCodes.Add);
            il.Emit(OpCodes.Ldarg, (short)i);
            il.Emit(parameters[i] == typeof(double) ? OpCodes.Stind_R8 : OpCodes.Stind_I8);
        }
        il.Emit(OpCodes.Ldloc, slots);
        il.Emit(OpCodes.Ldarg, (short)(parameters.Length - 1));
        il.Emit(OpCodes.Conv_I);
        // By address, because a generated assembly may not name internal methods.
        il.Emit(OpCodes.Ldc_I8, (long)(delegate*<ulong*, nint, ulong>)&Callback.Enter);
        il.Emit(OpCodes.Conv_I);
        il.EmitCalli(OpCodes.Calli, CallingConventions.Standard, typeof(ulong), [typeof(ulong*), typeof(nint)], null);
        if (result == typeof(void)) il.Emit(OpCodes.Pop);
        else if (result == typeof(double)) il.Emit(OpCodes.Call, typeof(BitConverter).GetMethod(nameof(BitConverter.UInt64BitsToDouble))!);
        il.Emit(OpCodes.Ret);
        return type.CreateType().GetMethod("Run")!.MethodHandle.GetFunctionPointer();
    }
}
