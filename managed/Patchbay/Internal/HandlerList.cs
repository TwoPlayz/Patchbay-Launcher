namespace Patchbay.Internal;

/// <summary>
/// Handlers of one event. An event of one mod knows its <paramref name="owner"/>. An event all mods
/// share finds the owner of every handler by itself.
/// </summary>
internal sealed class HandlerList<T>(ModLog? owner, string name) : SharedHandlers where T : Delegate
{
    /// <summary>After this many exceptions a handler is not worth another try.</summary>
    const int FailureLimit = 10;

    sealed class Handler(T action, ModLog owner)
    {
        public readonly T Action = action;
        public readonly ModLog Owner = owner;
        public int Failures;
    }

    readonly Lock gate = new();
    /// <summary>Replaced on every change, so a handler may add and remove handlers while running.</summary>
    Handler[] handlers = [];

    /// <summary>For an event that all mods share.</summary>
    public HandlerList(string name) : this(null, name) => Register(this);

    /// <summary>False as long as nobody listens, so that work for nobody can be left out.</summary>
    public bool IsUsed => handlers.Length > 0;

    public void Add(T action)
    {
        ArgumentNullException.ThrowIfNull(action);
        var mod = owner ?? ModScope.Log(ModScope.Of(action.Method.Module.Assembly) ?? ModScope.Current);
        lock (gate) handlers = [.. handlers, new Handler(action, mod)];
    }

    public void Remove(T action)
    {
        lock (gate)
        {
            int index = Array.FindLastIndex(handlers, handler => handler.Action == action);
            if (index >= 0) handlers = [.. handlers[..index], .. handlers[(index + 1)..]];
        }
    }

    public void Clear()
    {
        lock (gate) handlers = [];
    }

    protected override void RemoveOwner(ModLog mod)
    {
        lock (gate) handlers = [.. handlers.Where(handler => handler.Owner != mod)];
    }

    /// <summary>Calls all handlers whose mod is not resting.</summary>
    /// <param name="value">What happened.</param>
    /// <param name="call">Calls one handler. Make it static: some events happen for every note.</param>
    /// <param name="evenAtRest">Also calls the handlers of resting mods.</param>
    public void Raise<TValue>(TValue value, Action<T, TValue> call, bool evenAtRest = false)
    {
        foreach (var handler in handlers)
            if (evenAtRest || !handler.Owner.IsSuspended) Call(handler, value, call);
    }

    /// <summary>For something that happens once: calls every handler and forgets it. Those of resting mods wait.</summary>
    public void RaiseOnce<TValue>(TValue value, Action<T, TValue> call)
    {
        foreach (var handler in handlers)
        {
            if (handler.Owner.IsSuspended) continue;
            Forget(handler);
            Call(handler, value, call);
        }
    }

    void Call<TValue>(Handler handler, TValue value, Action<T, TValue> call)
    {
        var outer = ModScope.Current;
        ModScope.Current = handler.Owner;
        try
        {
            call(handler.Action, value);
        }
        catch (Exception exception)
        {
            Fail(handler, exception);
        }
        finally
        {
            ModScope.Current = outer;
        }
    }

    void Fail(Handler handler, Exception exception)
    {
        handler.Owner.Error($"A handler of {name} failed", exception);
        if (++handler.Failures < FailureLimit) return;
        Forget(handler);
        handler.Owner.Error($"The handler of {name} failed {FailureLimit} times and will not be called again.");
    }

    void Forget(Handler handler)
    {
        lock (gate) handlers = [.. handlers.Where(other => other != handler)];
    }
}

/// <summary>The events that all mods share, to take the handlers of one mod away.</summary>
internal abstract class SharedHandlers
{
    static readonly List<SharedHandlers> All = [];

    protected static void Register(SharedHandlers list)
    {
        lock (All) All.Add(list);
    }

    protected abstract void RemoveOwner(ModLog mod);

    public static void Remove(ModLog mod)
    {
        lock (All)
            foreach (var list in All) list.RemoveOwner(mod);
    }
}
