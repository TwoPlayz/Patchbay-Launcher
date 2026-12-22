using System.Reflection.Emit;
using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using Patchbay.Interop;

namespace Patchbay.Internal;

/// <summary>
/// Game delegates that run C# code.
///
/// A game delegate holds a target object and a <c>MethodInfo*</c>. The delegate's own constructor
/// fills in the rest, so everything the game does with delegates keeps working, combining
/// included. What we give it is a copy of the <c>MethodInfo</c> of the delegate's <c>Invoke</c> method
/// whose code pointers lead here. The game uses two of them: normal code calls the function
/// itself, with a signature that depends on the delegate type (<see cref="CallbackThunks"/>), and
/// generic code shared by all types goes through the invoker.
/// </summary>
internal static unsafe class DelegateBridge
{
    static readonly Lock Gate = new();
    static readonly List<Callback> Alive = [];
    static readonly Dictionary<(Delegate, nint), Callback> Latest = [];
    static int sweepAt = 64;

    /// <summary>Address of a game delegate of the given class that calls <paramref name="handler"/>.</summary>
    public static nint Create(GameClass type, Delegate handler)
    {
        lock (Gate)
        {
            var key = (handler, type.Pointer);
            if (Latest.TryGetValue(key, out var known) && Il2Cpp.HandleGetTarget(known.WeakDelegate) is var existing and not 0)
                return existing;
            if (Alive.Count >= sweepAt) Sweep();

            type.EnsureInitialized();
            var callback = new Callback(type, handler);
            // An object of its own: it is alive exactly as long as some delegate can still call us.
            nint target = Il2Cpp.ObjectNew(GameClass<Il2CppObject>.Info.Pointer);
            nint result = Il2Cpp.ObjectNew(type.Pointer);
            nint method = callback.Method;
            nint* arguments = stackalloc nint[2] { target, (nint)(&method) };
            type.FindMethod(".ctor", 2).Invoke(result, arguments, null);
            callback.WeakTarget = Il2Cpp.HandleNewWeak(target, 0);
            callback.WeakDelegate = Il2Cpp.HandleNewWeak(result, 0);
            Alive.Add(callback);
            Latest[key] = callback;
            return result;
        }
    }

    /// <summary>Frees callbacks no game delegate can reach any more.</summary>
    static void Sweep()
    {
        var dead = Alive.Where(callback => Il2Cpp.HandleGetTarget(callback.WeakTarget) == 0).ToHashSet();
        Alive.RemoveAll(dead.Contains);
        foreach (var (key, callback) in Latest)
            if (dead.Contains(callback)) Latest.Remove(key);
        foreach (var callback in dead) callback.Free();
        sweepAt = Math.Max(64, Alive.Count * 2);
    }
}

/// <summary>One C# method the game can call.</summary>
internal sealed unsafe class Callback
{
    delegate void Body(Delegate handler, nint* arguments, void* result);

    /// <summary>The copied <c>MethodInfo*</c>, followed by a handle that leads back to this object.</summary>
    public readonly nint Method;
    /// <summary>Weak handles: zero target once the game's collector removed the object.</summary>
    public nint WeakTarget, WeakDelegate;
    readonly Delegate handler;
    readonly Body body;
    readonly NativeLayout layout;
    readonly ModLog? owner;
    readonly GCHandle self;

    public Callback(GameClass type, Delegate handler)
    {
        this.handler = handler;
        var invoke = type.Methods.Single(method => method.Name == "Invoke");
        layout = new NativeLayout(invoke);
        body = Compile(type, invoke, handler);
        owner = ModScope.Of(handler.Method.Module.Assembly) ?? ModScope.Current;
        self = GCHandle.Alloc(this);

        Method = (nint)NativeMemory.Alloc((nuint)(Il2Cpp.Layout.MethodSize + sizeof(nint)));
        NativeMemory.Copy((void*)invoke.Info, (void*)Method, Il2Cpp.Layout.MethodSize);
        *(nint*)(Method + Il2Cpp.Layout.MethodCode) = *(nint*)(Method + Il2Cpp.Layout.MethodVirtualCode) = CallbackThunks.For(layout);
        *(nint*)(Method + Il2Cpp.Layout.MethodInvoker) = (nint)(delegate* unmanaged[Cdecl]<nint, nint, nint, nint*, void*, void>)&Invoker;
        *(nint*)(Method + Il2Cpp.Layout.MethodSize) = GCHandle.ToIntPtr(self);
    }

    public void Free()
    {
        Il2Cpp.HandleFree(WeakTarget);
        Il2Cpp.HandleFree(WeakDelegate);
        self.Free();
        NativeMemory.Free((void*)Method);
    }

    static Callback From(nint method) => (Callback)GCHandle.FromIntPtr(*(nint*)(method + Il2Cpp.Layout.MethodSize)).Target!;

    /// <summary>Called by generic code of the game, with arguments as in <see cref="GameMethod.Invoke"/>.</summary>
    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static void Invoker(nint code, nint method, nint target, nint* arguments, void* result) => From(method).Run(arguments, result);

    /// <summary>Called by the thunks with the native function's slots. Returns what belongs in the result register.</summary>
    public static ulong Enter(ulong* slots, nint method)
    {
        var callback = From(method);
        var layout = callback.layout;
        nint* arguments = stackalloc nint[layout.Parameters.Length];
        for (int i = 0; i < layout.Parameters.Length; i++)
        {
            var (index, indirect) = layout.Parameters[i];
            arguments[i] = indirect || !callback.isValue[i] ? (nint)slots[index] : (nint)(slots + index);
        }
        ulong result = 0;
        callback.Run(arguments, layout.HiddenResult ? (void*)slots[0] : &result);
        return layout.HiddenResult ? slots[0] : result;
    }

    void Run(nint* arguments, void* result)
    {
        var outer = ModScope.Current;
        ModScope.Current = owner;
        GameThread.Enter();
        try
        {
            if (layout.Result.Size > 0) NativeMemory.Clear(result, (nuint)layout.Result.Size);
            body(handler, arguments, result);
        }
        catch (Exception exception)
        {
            // The game goes on as if the handler had done nothing. Other handlers of the same
            // event would otherwise not run because of one mod.
            ModScope.Log(owner).Error($"A callback in {handler.Method.DeclaringType}.{handler.Method.Name} failed", exception);
        }
        finally
        {
            GameThread.Leave();
            ModScope.Current = outer;
        }
    }

    /// <summary>Whether argument n is the address of a value, even if the value fits a register.</summary>
    bool[] isValue = [];

    Body Compile(GameClass type, GameMethod invoke, Delegate handler)
    {
        var signature = handler.GetType().GetMethod("Invoke")!;
        var parameters = signature.GetParameters();
        bool fits = parameters.Length == invoke.ParameterCount
            && SignatureMatch.Compare(signature.ReturnType, Il2Cpp.MethodGetReturnType(invoke.Info)) != SignatureMatch.Fit.No;
        for (int i = 0; i < parameters.Length && fits; i++)
            fits = SignatureMatch.Compare(parameters[i].ParameterType, invoke.ParameterType(i)) != SignatureMatch.Fit.No;
        if (!fits) throw new ArgumentException($"{handler.GetType()} does not have the parameters and result of {invoke}.");

        isValue = new bool[parameters.Length];
        var method = new DynamicMethod($"Callback {type.Name}", typeof(void),
            [typeof(Delegate), typeof(nint*), typeof(void*)], typeof(Callback).Module, skipVisibility: true);
        var il = method.GetILGenerator();
        bool returns = signature.ReturnType != typeof(void);
        if (returns) il.Emit(OpCodes.Ldarg_2);
        il.Emit(OpCodes.Ldarg_0);
        il.Emit(OpCodes.Castclass, handler.GetType());
        var afterwards = new List<Action>();
        for (int i = 0; i < parameters.Length; i++)
        {
            var game = invoke.Parameter(i);
            isValue[i] = game.IsValueType || game.IsByRef;
            var slot = new Slot(i, isValue[i]);
            void Locate() => SlotIl.Locate(il, () => il.Emit(OpCodes.Ldarg_1), slot);
            var parameter = parameters[i].ParameterType;
            if (parameter.IsByRef) afterwards.Add(SlotIl.PushReference(il, parameter.GetElementType()!, Locate));
            else
            {
                Locate();
                SlotIl.Read(il, parameter);
            }
        }
        il.Emit(OpCodes.Callvirt, signature);
        if (returns) SlotIl.Write(il, signature.ReturnType);
        foreach (var store in afterwards) store();
        il.Emit(OpCodes.Ret);
        return method.CreateDelegate<Body>();
    }
}
