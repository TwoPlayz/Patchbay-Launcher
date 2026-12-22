using System.Reflection;
using System.Reflection.Emit;
using Patchbay.Internal;
using Patchbay.Interop;

namespace Patchbay.Runtime;

/// <summary>
/// Compiles the call of a patch method: takes its parameters out of the native slots, calls it and
/// stores what it changed. Numbers and plain structs are never boxed or copied to the heap.
/// </summary>
internal static class PatchCompiler
{
    const BindingFlags Members = BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic;

    static readonly FieldInfo Slots = typeof(CallState).GetField(nameof(CallState.Slots))!;
    static readonly FieldInfo Result = typeof(CallState).GetField(nameof(CallState.Result))!;
    static readonly FieldInfo Cells = typeof(CallState).GetField(nameof(CallState.Cells))!;

    /// <param name="patch">The patch method.</param>
    /// <param name="kind">When it runs.</param>
    /// <param name="target">The method in <c>StageTour.dll</c>, for names and C# types.</param>
    /// <param name="game">The same method in the game, for the registers.</param>
    /// <exception cref="PatchException">The patch method does not fit; the message says what to change.</exception>
    public static PatchBody Compile(MethodInfo patch, PatchKind kind, MethodBase target, GameMethod game)
    {
        var layout = new NativeLayout(game);
        var parameters = target.GetParameters();
        var returned = target is MethodInfo { ReturnType: var type } ? type : typeof(void);
        CheckReturn(patch, kind, returned);

        // In the mod's own module, so that the runtime's stack traces and Log find the mod.
        var method = new DynamicMethod($"Call {patch.Name}", typeof(Flow),
            [typeof(CallState).MakeByRefType(), typeof(int)], patch.Module, skipVisibility: true);
        var il = method.GetILGenerator();
        void LoadSlots()
        {
            il.Emit(OpCodes.Ldarg_0);
            il.Emit(OpCodes.Ldfld, Slots);
        }
        void LocateResult()
        {
            il.Emit(OpCodes.Ldarg_0);
            il.Emit(OpCodes.Ldfld, Result);
        }

        var afterwards = new List<Action>();
        bool hasCells = false;
        // For the value a replacement returns: Write takes the address first.
        bool stores = kind == PatchKind.Replace && returned != typeof(void);
        if (stores) LocateResult();

        foreach (var parameter in patch.GetParameters())
        {
            var wanted = parameter.ParameterType;
            if (parameter.Name == "original")
            {
                CheckOriginal(wanted, kind, returned);
                il.Emit(OpCodes.Ldarg_0);
                il.Emit(OpCodes.Ldarg_1);
                il.Emit(OpCodes.Newobj, wanted.GetConstructor(Members, [typeof(CallState).MakeByRefType(), typeof(int)])!);
                continue;
            }

            Action locate;
            if (parameter.Name == "self")
            {
                if (layout.Self is not { } self) throw new PatchException("the method is static, so there is no \"self\"");
                CheckType(parameter, target.DeclaringType!, mayChange: self.Indirect);
                locate = () => SlotIl.Locate(il, LoadSlots, self);
            }
            else if (parameter.Name == "result" && returned != typeof(void))
            {
                if (kind == PatchKind.Replace) throw new PatchException("a replacement returns its result, it has no parameter \"result\"");
                CheckType(parameter, returned, mayChange: true);
                locate = LocateResult;
            }
            else
            {
                int index = Array.FindIndex(parameters, candidate => candidate.Name == parameter.Name);
                if (index < 0) throw Unknown(parameter, kind, parameters, returned, target.IsStatic);
                CheckType(parameter, parameters[index].ParameterType, mayChange: true);
                locate = () => SlotIl.Locate(il, LoadSlots, layout.Parameters[index]);
            }

            if (!wanted.IsByRef)
            {
                locate();
                SlotIl.Read(il, wanted);
            }
            else if (kind == PatchKind.Replace && !wanted.GetElementType()!.IsValueType)
            {
                afterwards.Add(PushCell(il, wanted.GetElementType()!, locate));
                hasCells = true;
            }
            else afterwards.Add(SlotIl.PushReference(il, wanted.GetElementType()!, locate));
        }

        il.Emit(OpCodes.Call, patch);
        if (stores) SlotIl.Write(il, returned);
        foreach (var store in afterwards) store();
        if (hasCells)
        {
            il.Emit(OpCodes.Ldarg_0);
            il.Emit(OpCodes.Ldnull);
            il.Emit(OpCodes.Stfld, Cells);
        }
        if (patch.ReturnType != typeof(Flow)) il.Emit(OpCodes.Ldc_I4_0);
        il.Emit(OpCodes.Ret);
        return method.CreateDelegate<PatchBody>();
    }

    /// <summary>A variable that <c>original.Invoke()</c> can find, see <see cref="ArgumentCell"/>.</summary>
    static Action PushCell(ILGenerator il, Type type, Action locate)
    {
        var cellType = typeof(ArgumentCell<>).MakeGenericType(type);
        var cell = il.DeclareLocal(cellType);
        locate();
        il.Emit(OpCodes.Ldarg_0);
        il.Emit(OpCodes.Ldfld, Cells);
        il.Emit(OpCodes.Newobj, cellType.GetConstructors()[0]);
        il.Emit(OpCodes.Stloc, cell);
        il.Emit(OpCodes.Ldarg_0);
        il.Emit(OpCodes.Ldloc, cell);
        il.Emit(OpCodes.Stfld, Cells);
        il.Emit(OpCodes.Ldloc, cell);
        il.Emit(OpCodes.Ldflda, cellType.GetField(nameof(ArgumentCell<int>.Value))!);
        return () =>
        {
            il.Emit(OpCodes.Ldloc, cell);
            il.Emit(OpCodes.Callvirt, cellType.GetMethod(nameof(ArgumentCell.Flush))!);
        };
    }

    static void CheckReturn(MethodInfo patch, PatchKind kind, Type returned)
    {
        switch (kind)
        {
            case PatchKind.Before when patch.ReturnType == typeof(Flow):
                if (returned != typeof(void) && !patch.GetParameters().Any(parameter => parameter.Name == "result" && parameter.ParameterType.IsByRef))
                    throw new PatchException($"it can skip a method that returns {Name(returned)}, so it needs a parameter \"ref {Name(returned)} result\"");
                break;
            case PatchKind.Before when patch.ReturnType != typeof(void):
                throw new PatchException($"a Before patch returns void or Flow, not {Name(patch.ReturnType)}");
            case PatchKind.After when patch.ReturnType != typeof(void):
                throw new PatchException($"an After patch returns void, not {Name(patch.ReturnType)}; use \"ref result\" to change the result");
            case PatchKind.Replace when patch.ReturnType != returned:
                throw new PatchException($"a replacement returns what the method returns, {Name(returned)}, not {Name(patch.ReturnType)}");
        }
    }

    static void CheckOriginal(Type wanted, PatchKind kind, Type returned)
    {
        if (kind != PatchKind.Replace) throw new PatchException("only Replace patches have a parameter \"original\"");
        var expected = returned == typeof(void) ? typeof(Original) : typeof(Original<>).MakeGenericType(returned);
        if (wanted != expected) throw new PatchException($"\"original\" has to be {Name(expected)}, not {Name(wanted)}");
    }

    static void CheckType(ParameterInfo parameter, Type actual, bool mayChange)
    {
        var wanted = parameter.ParameterType;
        if (actual.IsByRef) actual = actual.GetElementType()!;
        if (wanted.IsByRef)
        {
            if (!mayChange) throw new PatchException($"\"{parameter.Name}\" cannot be ref");
            wanted = wanted.GetElementType()!;
        }
        // A base class is fine for looking at an object, but not for storing one.
        bool isBase = !parameter.ParameterType.IsByRef && wanted.IsAssignableTo(typeof(Il2CppObject)) && wanted.IsAssignableFrom(actual);
        if (wanted != actual && !isBase)
            throw new PatchException($"\"{parameter.Name}\" is {Name(actual)} in the game, not {Name(wanted)}");
    }

    static PatchException Unknown(ParameterInfo parameter, PatchKind kind, ParameterInfo[] parameters, Type returned, bool isStatic)
    {
        var known = new List<string>();
        if (!isStatic) known.Add("self");
        known.AddRange(parameters.Select(candidate => candidate.Name!));
        if (kind == PatchKind.Replace) known.Add("original");
        else if (returned != typeof(void)) known.Add("result");
        return new PatchException($"the method has no parameter \"{parameter.Name}\"; possible names are {string.Join(", ", known)}");
    }

    public static string Name(Type type)
    {
        if (type.IsByRef) return "ref " + Name(type.GetElementType()!);
        if (Nullable.GetUnderlyingType(type) is { } value) return Name(value) + "?";
        if (type.IsGenericType) return $"{type.Name.Split('`')[0]}<{string.Join(", ", type.GenericTypeArguments.Select(Name))}>";
        return Type.GetTypeCode(type) switch
        {
            _ when type.IsEnum => type.Name,
            System.TypeCode.Boolean => "bool",
            System.TypeCode.Byte => "byte",
            System.TypeCode.SByte => "sbyte",
            System.TypeCode.Char => "char",
            System.TypeCode.Int16 => "short",
            System.TypeCode.UInt16 => "ushort",
            System.TypeCode.Int32 => "int",
            System.TypeCode.UInt32 => "uint",
            System.TypeCode.Int64 => "long",
            System.TypeCode.UInt64 => "ulong",
            System.TypeCode.Single => "float",
            System.TypeCode.Double => "double",
            System.TypeCode.String => "string",
            _ => type == typeof(void) ? "void" : type.Name,
        };
    }
}

/// <summary>A patch that does not fit the game. The message completes "The patch X cannot be used: ...".</summary>
internal sealed class PatchException(string message) : Exception(message);
