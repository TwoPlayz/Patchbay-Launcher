using Patchbay.Internal;

namespace Patchbay;

/// <summary>A scene the game has loaded.</summary>
/// <param name="Name">Name of the scene.</param>
/// <param name="Handle">Number that identifies this loaded copy of the scene.</param>
/// <param name="IsAdditive">Whether it was added to the scenes that were already there.</param>
public readonly record struct SceneInfo(string Name, int Handle, bool IsAdditive);

/// <summary>
/// Things that happen while the game runs. All handlers run on the main thread. They are removed
/// by themselves when the mod is switched off; a handler that keeps failing is removed as well.
/// </summary>
public sealed class ModEvents
{
    readonly HandlerList<Action<float>> update, lateUpdate;
    readonly HandlerList<Action<SceneInfo>> sceneLoaded;
    readonly HandlerList<Action> quit;

    internal ModEvents(ModLog log)
    {
        update = new(log, nameof(Update));
        lateUpdate = new(log, nameof(LateUpdate));
        sceneLoaded = new(log, nameof(SceneLoaded));
        quit = new(log, nameof(Quit));
    }

    /// <summary>Once per frame. The number is Unity's <c>Time.deltaTime</c>: seconds since the last frame.</summary>
    public event Action<float> Update { add => update.Add(value); remove => update.Remove(value); }

    /// <summary>Once per frame after all scripts of the game had their <c>Update</c> and <c>LateUpdate</c>.</summary>
    public event Action<float> LateUpdate { add => lateUpdate.Add(value); remove => lateUpdate.Remove(value); }

    /// <summary>After the game loaded a scene.</summary>
    public event Action<SceneInfo> SceneLoaded { add => sceneLoaded.Add(value); remove => sceneLoaded.Remove(value); }

    /// <summary>The game is about to close. Not raised if it crashes or is ended by force.</summary>
    public event Action Quit { add => quit.Add(value); remove => quit.Remove(value); }

    internal void RaiseUpdate(float seconds) => update.Raise(seconds, static (handler, seconds) => handler(seconds));

    internal void RaiseLateUpdate(float seconds) => lateUpdate.Raise(seconds, static (handler, seconds) => handler(seconds));

    internal void RaiseSceneLoaded(SceneInfo scene) => sceneLoaded.Raise(scene, static (handler, scene) => handler(scene));

    internal void RaiseQuit() => quit.Raise(0, static (handler, _) => handler(), evenAtRest: true);
    internal void Clear()
    {
        update.Clear();
        lateUpdate.Clear();
        sceneLoaded.Clear();
        quit.Clear();
    }
}
