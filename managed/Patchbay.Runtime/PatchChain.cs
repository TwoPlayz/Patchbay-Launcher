using System.Runtime.CompilerServices;
using System.Runtime.InteropServices;
using Patchbay.Internal;
using Patchbay.Interop;

namespace Patchbay.Runtime;

internal enum PatchKind
{
    Before,
    Replace,
    After,
}

/// <summary>Calls one patch method. Compiled by <see cref="PatchCompiler"/> for exactly this method.</summary>
/// <param name="state">The call.</param>
/// <param name="next">The level that <c>original</c> stands for.</param>
internal delegate Flow PatchBody(ref CallState state, int next);

/// <summary>One patch method on one method of the game.</summary>
/// <param name="kind">When it runs.</param>
/// <param name="name">For messages.</param>
/// <param name="owner">The mod it belongs to.</param>
/// <param name="priority">Higher ones run first.</param>
/// <param name="body">The compiled call.</param>
/// <param name="isEssential">Belongs to the runtime itself and is never switched off.</param>
internal sealed class Patch(PatchKind kind, string name, ModLog owner, Priority priority, PatchBody body, bool isEssential = false)
{
    const int FailureLimit = 10;

    public readonly PatchKind Kind = kind;
    public readonly ModLog Owner = owner;
    public readonly Priority Priority = priority;
    public readonly PatchBody Body = body;
    int failures;
    bool isBroken;

    public bool IsOff => isBroken || Owner.IsSuspended;

    public void Fail(Exception exception)
    {
        Owner.Error($"The patch {name} failed", exception);
        if (isEssential || Interlocked.Increment(ref failures) != FailureLimit) return;
        isBroken = true;
        Owner.Error($"The patch {name} failed {FailureLimit} times and is switched off until the game is started again.");
    }
}

/// <summary>
/// All patches on one method of the game, behind a single native hook. The hook stays in place
/// when the last patch is gone, because a thread may be inside of it at any time.
/// </summary>
internal sealed unsafe class PatchChain : CallChain
{
    /// <summary>The loader's limit for one call.</summary>
    const int SlotLimit = 64;

    static readonly Lock Gate = new();
    static readonly Dictionary<nint, PatchChain> ByAddress = [];
    // A hook's context is the position in here. The array is replaced when it grows.
    static volatile PatchChain[] installed = [];

    readonly GameMethod method;
    readonly NativeLayout layout;
    // Immutable, so that a running call is not disturbed by a change.
    Patch[] before = [], replace = [], after = [];
    volatile nint original;

    PatchChain(GameMethod method)
    {
        this.method = method;
        layout = new NativeLayout(method);
    }

    /// <summary>Says why a method cannot be hooked, or returns null.</summary>
    public static string? Problem(GameMethod method)
    {
        if (method.IsGeneric || Il2Cpp.MethodIsInflated(method.Info) != 0)
            return "it is generic, and the game shares the code of generic methods between types";
        if (method.Code == 0) return "it has no code in the game; it is abstract, or Unity removed it because the game never uses it";
        if (method.ParameterCount + 3 > SlotLimit) return "it has too many parameters";
        lock (Gate)
            return ByAddress.TryGetValue(method.Code, out var chain) && chain.method.Info != method.Info
                ? $"its code is shared with {chain.method}, which is patched already" : null;
    }

    /// <exception cref="InvalidOperationException">The method cannot be hooked; the message says why.</exception>
    public static void Add(GameMethod method, Patch patch)
    {
        lock (Gate)
        {
            if (Problem(method) is { } problem) throw new InvalidOperationException(problem);
            if (!ByAddress.TryGetValue(method.Code, out var chain))
            {
                chain = new PatchChain(method);
                int position = installed.Length;
                installed = [.. installed, chain];
                chain.original = Host.InstallHook(method.Code, position, &Dispatch);
                ByAddress.Add(method.Code, chain);
            }
            ref var list = ref chain.List(patch.Kind);
            // OrderBy keeps the order of equal elements, which is the load order.
            list = [.. list.Append(patch).OrderByDescending(static patch => patch.Priority)];
        }
    }

    /// <summary>Takes all patches of a mod away.</summary>
    public static void RemoveAll(ModLog owner)
    {
        lock (Gate)
            foreach (var chain in ByAddress.Values)
                foreach (var kind in Enum.GetValues<PatchKind>())
                {
                    ref var list = ref chain.List(kind);
                    list = [.. list.Where(patch => patch.Owner != owner)];
                }
    }

    ref Patch[] List(PatchKind kind)
    {
        switch (kind)
        {
            case PatchKind.Before: return ref before;
            case PatchKind.Replace: return ref replace;
            default: return ref after;
        }
    }

    [UnmanagedCallersOnly(CallConvs = [typeof(CallConvCdecl)])]
    static uint Dispatch(nint context, CallFrame* frame)
    {
        try
        {
            return installed[context].Run(frame);
        }
        catch (Exception exception)
        {
            // Patches are guarded one by one, so this is a mistake in the runtime. An exception that
            // leaves this method would end the game.
            Host.Log(ModLog.Level.Error, "runtime", $"internal error while running patches: {exception}");
            frame->ResultInt = frame->ResultFloat = 0;
            return 0;
        }
    }

    uint Run(CallFrame* frame)
    {
        // Another thread can get here before the loader has told us where the original is.
        if (original == 0) SpinWait.SpinUntil(() => original != 0);

        bool[] isFloat = layout.IsFloat;
        ulong* slots = stackalloc ulong[Math.Max(isFloat.Length, 4)];
        for (int i = 0; i < isFloat.Length; i++)
            slots[i] = i >= 4 ? frame->Stack[i - 4] : isFloat[i] ? frame->Float[i] : frame->Int[i];

        ulong result = 0;
        ulong hidden = slots[0];
        var state = new CallState { Chain = this, Slots = slots, Result = layout.HiddenResult ? (void*)hidden : &result };

        GameThread.Enter();
        try
        {
            if (RunBefore(ref state)) Next(ref state, 0);
            if (state.Thrown == 0) RunAfter(ref state);
        }
        finally
        {
            GameThread.Leave();
        }
        if (state.Thrown != 0)
        {
            frame->ResultInt = (ulong)state.Thrown;
            return 1;
        }
        // The caller looks at one of the two, depending on the type.
        frame->ResultInt = layout.HiddenResult ? hidden : result;
        frame->ResultFloat = result;
        return 0;
    }

    bool RunBefore(ref CallState state)
    {
        var patches = before;
        if (patches.Length == 0) return true;
        // Patches may read the result before they set it.
        if (layout.HiddenResult) NativeMemory.Clear(state.Result, (nuint)layout.Result.Size);
        bool goOn = true;
        foreach (var patch in patches)
        {
            if (patch.IsOff) continue;
            try
            {
                if (patch.Body(ref state, 0) == Flow.Skip) goOn = false;
            }
            catch (Exception exception)
            {
                patch.Fail(exception);
            }
        }
        return goOn;
    }

    void RunAfter(ref CallState state)
    {
        foreach (var patch in after)
        {
            if (patch.IsOff) continue;
            try
            {
                patch.Body(ref state, 0);
            }
            catch (Exception exception)
            {
                patch.Fail(exception);
            }
        }
    }

    public override void Next(ref CallState state, int level)
    {
        var patches = replace;
        while (level < patches.Length && patches[level].IsOff) level++;
        if (level >= patches.Length)
        {
            CallGame(ref state);
            return;
        }
        int calls = state.GameCalls;
        try
        {
            patches[level].Body(ref state, level + 1);
            // It may have caught an exception of the game.
            state.Thrown = 0;
        }
        catch (Il2CppException exception) when (state.Thrown != 0 && exception.GameException.Pointer == state.Thrown)
        {
            // The game's own exception on its way through the patch, to where it was going anyway.
        }
        catch (Exception exception)
        {
            state.Cells = null;
            patches[level].Fail(exception);
            // Do its work without it, unless the game's method ran already: twice would be worse.
            if (state.GameCalls == calls) Next(ref state, level + 1);
        }
    }

    void CallGame(ref CallState state)
    {
        state.GameCalls++;
        CallResult outcome;
        Il2Cpp.Call(original, state.Slots, (nuint)layout.SlotCount, &outcome);
        state.Thrown = outcome.Exception;
        if (!layout.HiddenResult && outcome.Exception == 0)
            *(ulong*)state.Result = layout.Result.IsFloat ? outcome.Float : outcome.Int;
    }
}
