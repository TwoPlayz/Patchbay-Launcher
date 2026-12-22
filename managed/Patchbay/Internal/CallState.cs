using Patchbay.Interop;

namespace Patchbay.Internal;

/// <summary>One call of a patched method, on the stack of the thread that makes it.</summary>
internal unsafe struct CallState
{
    public CallChain Chain;
    /// <summary>All argument slots. What a patch changes here is what the game's method gets.</summary>
    public ulong* Slots;
    /// <summary>Where the result is, or will be.</summary>
    public void* Result;
    /// <summary>The exception of the game that is on its way to the caller, or zero.</summary>
    public nint Thrown;
    /// <summary>How often the game's own method ran.</summary>
    public int GameCalls;
    /// <summary>Variables of a replacing patch that have to reach the slots before the original runs.</summary>
    public ArgumentCell? Cells;
}

/// <summary>The replacements of one method, followed by the method itself.</summary>
internal abstract class CallChain
{
    /// <summary>
    /// Runs the replacement at <paramref name="level"/>, or the game's method after the last one.
    /// Reports an exception of the game in <see cref="CallState.Thrown"/>.
    /// </summary>
    public abstract void Next(ref CallState state, int level);

    /// <summary>What <c>original.Invoke()</c> does.</summary>
    public static void CallOriginal(ref CallState state, int level)
    {
        var cells = state.Cells;
        for (var cell = cells; cell is not null; cell = cell.Next) cell.Flush();
        state.Cells = null;
        state.Chain.Next(ref state, level);
        state.Cells = cells;
        if (state.Thrown != 0) throw new Il2CppException(state.Thrown);
        for (var cell = cells; cell is not null; cell = cell.Next) cell.Reload();
    }
}

/// <summary>
/// The variable behind a <c>ref</c> parameter of a replacing patch, for types that cannot stay in
/// the game's memory.
/// </summary>
internal abstract class ArgumentCell(ArgumentCell? next)
{
    public readonly ArgumentCell? Next = next;

    public abstract void Flush();
    public abstract void Reload();
}

internal sealed unsafe class ArgumentCell<T> : ArgumentCell
{
    public T Value;
    readonly void* location;
    T stored;

    public ArgumentCell(void* location, ArgumentCell? next) : base(next)
    {
        this.location = location;
        Value = stored = Marshaller<T>.Read(location);
    }

    public override void Flush()
    {
        Marshaller<T>.WriteBack(location, stored, Value);
        stored = Value;
    }

    public override void Reload() => Value = stored = Marshaller<T>.Read(location);
}
