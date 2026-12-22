namespace Patchbay.Internal;

/// <summary>
/// Between the runtime and Patchbay.Game. Both know only this, because the runtime has to work when
/// Patchbay.Game does not fit the game.
/// </summary>
internal static class GameLink
{
    /// <summary>
    /// Set by the runtime. Prepares the patch methods of some types and returns what puts them on
    /// the game. What is wrong with them is added to the list.
    /// </summary>
    public static Func<IEnumerable<Type>, ModLog, List<string>, Action> Bind = static (_, _, problems) =>
    {
        problems.Add("The runtime is not running.");
        return static () => { };
    };

    /// <summary>Raised every frame on the main thread, before the mods.</summary>
    public static event Action? Frame;

    public static void RaiseFrame() => Frame?.Invoke();
}
