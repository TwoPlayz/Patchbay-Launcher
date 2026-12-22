using Alpha;
using Game;
using Patchbay;

namespace Fails;

/// <summary>
/// Brings its own copy of a library and then fails to load. Nothing it set up before may stay.
/// </summary>
public sealed class FailsMod : Mod
{
    protected override void OnLoad()
    {
        Log.Info($"library says {AlphaMod.Greet("Fails")} in {System.Runtime.Loader.AssemblyLoadContext.GetLoadContext(typeof(AlphaMod).Assembly)!.Name}");
        Events.Update += _ => Log.Info("still here");
        _ = Later();
        throw new InvalidOperationException("no luck today");
    }

    async Task Later()
    {
        await Task.Run(static () => { });
        Log.Info("still waiting for something");
    }
}

static class Patches
{
    [After(typeof(Player), nameof(Player.Finish))]
    static void Finish() => Log.Info("still patched");
}
