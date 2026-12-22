using RebirthClient.Gameplay;

namespace Patchbay.Internal;

/// <summary>Follows the object that runs a song. The game makes a new one for every song and every restart.</summary>
internal static class Stage
{
    public static readonly GameGroup Group = new("Game.Songs, Game.Score and Game.Notes", static () => [typeof(Stage)], static () => Frame());

    static GameplayManager? manager;
    static bool hasStarted;

    /// <summary>Counts the songs and restarts.</summary>
    public static int Round { get; private set; }

    /// <summary>The object that runs the song, from the song's beginning until the scene is gone.</summary>
    public static GameplayManager? Playing => hasStarted ? manager : null;

    [After(typeof(GameplayManager), nameof(GameplayManager.Awake))]
    static void Built(GameplayManager self) => (manager, hasStarted) = (self, false);

    [Before(typeof(GameplayManager), nameof(GameplayManager.OnDestroy))]
    static void Gone(GameplayManager self)
    {
        if (manager?.Pointer == self.Pointer) (manager, hasStarted) = (null, false);
    }

    static void Frame()
    {
        if (hasStarted || manager is null || !manager._songStarted) return;
        hasStarted = true;
        Round++;
    }
}
