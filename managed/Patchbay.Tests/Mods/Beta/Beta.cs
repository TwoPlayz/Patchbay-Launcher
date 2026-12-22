using Alpha;
using Game;
using Patchbay;

namespace Beta;

/// <summary>Uses the class of another mod, and has a handler that always fails. The tests make it a lobby mod.</summary>
public sealed class BetaMod : Mod
{
    protected override void OnLoad()
    {
        Log.Info($"Alpha says: {AlphaMod.Greet("Beta")}");
        var speed = Settings.Bind("speed", 1f, min: 0.5f, max: 3f);
        speed.Changed += value => Log.Info($"speed is {value}, on {IsActive}");
        Events.Update += static _ => throw new InvalidOperationException("Beta's update");
    }

    protected override void OnActivated() => Log.Info($"on {IsActive}");

    protected override void OnDeactivated()
    {
        Log.Info($"off {IsActive}");
        _ = After("a frame", static async () => await MainThread.NextFrame());
        _ = After("a pause", static () => Task.Delay(1));
        _ = After("a thread", static () => Task.Run(static () => { }));
    }

    async Task After(string what, Func<Task> wait)
    {
        await wait();
        Log.Info($"after {what}, on {IsActive}");
    }

    protected override void OnUnload() => Log.Info("unload");
}

static class Patches
{
    [After(typeof(Player), nameof(Player.Finish))]
    static void Finish(int score) => Log.Info($"finished with {score}");
}
