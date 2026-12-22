using System.Collections;

namespace Patchbay;

/// <summary>
/// What a coroutine can <c>yield return</c> to wait. <c>null</c> waits for the next frame, another
/// <see cref="IEnumerator"/> runs that one to its end first, and a <see cref="Coroutine"/> waits
/// until that one is not running anymore.
/// </summary>
public sealed class Wait
{
    readonly Func<float, bool> isOver;

    Wait(Func<float, bool> isOver) => this.isOver = isOver;

    /// <summary>Waits in game time, which stops while the game is paused through its time scale.</summary>
    /// <param name="seconds">How long.</param>
    public static Wait Seconds(float seconds) => new(delta => (seconds -= delta) <= 0);

    /// <summary>Waits for a number of frames.</summary>
    /// <param name="count">How many; one is the same as <c>yield return null</c>.</param>
    public static Wait Frames(int count) => new(_ => --count <= 0);

    /// <summary>Waits until a condition is true. It is checked once per frame.</summary>
    /// <param name="condition">The condition.</param>
    public static Wait Until(Func<bool> condition) => new(_ => condition());

    internal bool IsOver(float delta) => isOver(delta);
}

/// <summary>
/// A running coroutine, started with <see cref="Mod.StartCoroutine"/>. Another one can wait for it with
/// <c>yield return</c>, and goes on however this one ends: at its end, stopped or failed.
/// </summary>
public sealed class Coroutine
{
    // The innermost routine is on top.
    readonly Stack<IEnumerator> routines = new();
    Wait? wait;
    Coroutine? waitsFor;

    internal Coroutine(IEnumerator routine) => routines.Push(routine);

    /// <summary>False once it came to its end, failed or was stopped.</summary>
    public bool IsRunning => routines.Count > 0;

    /// <summary>What it has waited for is over, but it has not gone on yet.</summary>
    internal bool IsNext => IsRunning && waitsFor is { IsRunning: false };

    /// <summary>Ends it before its next step. Its <c>finally</c> blocks run. A coroutine it waits for goes on.</summary>
    public void Stop()
    {
        if (!routines.TryPop(out var routine)) return;
        try
        {
            (routine as IDisposable)?.Dispose();
        }
        finally
        {
            Stop();
        }
    }

    /// <summary>Runs it up to its next <c>yield return</c> that waits.</summary>
    internal void Step(float delta)
    {
        if (waitsFor is { IsRunning: true } || wait?.IsOver(delta) == false) return;
        (wait, waitsFor) = (null, null);
        while (routines.TryPeek(out var routine))
        {
            bool goesOn = routine.MoveNext();
            // If it stopped itself, the stack is empty but its finally blocks are still to run.
            bool stopped = routines.Count == 0;
            if (!goesOn || stopped)
            {
                routines.TryPop(out _);
                (routine as IDisposable)?.Dispose();
                continue;
            }
            switch (routine.Current)
            {
                case null: return;
                case Wait next: wait = next; return;
                case IEnumerator inner: routines.Push(inner); break;
                case Coroutine { IsRunning: false }: break;
                case Coroutine other:
                    if (other.IsWaitingFor(this)) throw new InvalidOperationException("A coroutine cannot wait for itself, or for one that waits for it: none of them would ever go on.");
                    waitsFor = other;
                    return;
                case var other: throw new InvalidOperationException(
                    $"A coroutine cannot wait for a {other.GetType()}. Return null, a Wait, another IEnumerator or a Coroutine.");
            }
        }
    }

    /// <summary>Whether it cannot go on before the other one has ended, which is also true for itself.</summary>
    bool IsWaitingFor(Coroutine other)
    {
        for (var next = this; next is { IsRunning: true }; next = next.waitsFor)
            if (next == other) return true;
        return false;
    }
}

/// <summary>The coroutines of one mod.</summary>
internal sealed class CoroutineScheduler(ModLog log)
{
    readonly List<Coroutine> running = [];

    public Coroutine Start(IEnumerator routine)
    {
        ArgumentNullException.ThrowIfNull(routine);
        var coroutine = new Coroutine(routine);
        // The first part runs right away, as in Unity.
        if (Step(coroutine, 0)) running.Add(coroutine);
        return coroutine;
    }

    public void Tick(float delta)
    {
        // Coroutines started by one of these are behind the ones that were there before, and had
        // their first step already.
        for (int i = 0, count = running.Count; i < count; i++) Step(running[i], delta);
        // Who waited for one behind it goes on in the same frame, or a long chain would need many.
        while (running.Find(static coroutine => coroutine.IsNext) is { } next) Step(next, 0);
        running.RemoveAll(static coroutine => !coroutine.IsRunning);
    }

    public void StopAll()
    {
        foreach (var coroutine in running.ToArray()) Stop(coroutine);
        running.Clear();
    }

    bool Step(Coroutine coroutine, float delta)
    {
        try
        {
            coroutine.Step(delta);
        }
        catch (Exception exception)
        {
            log.Error("A coroutine failed and was stopped", exception);
            Stop(coroutine);
        }
        return coroutine.IsRunning;
    }

    void Stop(Coroutine coroutine)
    {
        try
        {
            coroutine.Stop();
        }
        catch (Exception exception)
        {
            log.Error("Stopping a coroutine failed", exception);
        }
    }
}
