using System.Collections;
using Game;
using Patchbay;

namespace Alpha;

/// <summary>Uses one of everything, and offers something to other mods.</summary>
public sealed class AlphaMod : Mod
{
    public static string Greet(string name) => $"hello {name}";

    protected override void OnLoad()
    {
        var speed = Settings.Bind("speed", 1.5f, "Scroll speed", min: 0.5f, max: 3f);
        Log.Debug($"loading with speed {speed.Value}");
        speed.Changed += value => Log.Info($"speed is {value}");
        speed.Value = 2;
        bool late = false;
        Events.LateUpdate += seconds =>
        {
            if (!late) Log.Info($"late {seconds}");
            late = true;
        };
        Events.SceneLoaded += scene => Log.Info($"scene {scene.Name} {scene.Handle} {scene.IsAdditive}");
        Events.Quit += () => Log.Info("quit");
        StartCoroutine(Count());
        _ = Work();
    }

    protected override void OnUnload() => Log.Info("unload");

    IEnumerator Count()
    {
        yield return Wait.Seconds(0.5f);
        Log.Info("coroutine after 0.5");
    }

    async Task Work()
    {
        await Task.Run(() => Thread.Sleep(10));
        Log.Info($"back on the main thread: {MainThread.IsCurrent}");
    }
}

static class Patches
{
    [Before(typeof(Player), nameof(Player.Finish))]
    static void Finish(ref int score) => score *= 2;
}
