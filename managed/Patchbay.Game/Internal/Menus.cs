using RebirthClient.Common;
using RebirthClient.Common.Loading;
using RebirthClient.Common.Menu;
using RebirthClient.Menu.SplashScreen;
using UnityEngine;

namespace Patchbay.Internal;

/// <summary>Follows the menus of the scene that is open. The game builds new ones for every scene.</summary>
internal static class Menus
{
    public static readonly GameGroup Group = new("Game.Ready, Game.Menu and Game.UI", static () => [typeof(Menus)], static () => Frame(),
        numbers: static () => [(SceneIndex.Menu, nameof(SceneIndex.Menu)), (SceneIndex.Gameplay, nameof(SceneIndex.Gameplay))]);
    public static readonly HandlerList<Action> Ready = new("Game.Ready"), Opened = new("Game.Menu.Opened");

    static MenuManager? manager;
    static SplashScreen? splash;
    static bool isReady, isAnnounced;

    /// <summary>The menus of this scene, or null while the game loads or waits for the first button.</summary>
    public static MenuManager? Current => manager != null && !GlobalVariables.LoadingManager.IsLoading && !IsAtSplash ? manager : null;

    /// <summary>In a song there are menus as well, such as the one for a pause.</summary>
    public static bool IsInSong => GlobalVariables.LoadingManager.CurrentScene == SceneIndex.Gameplay;

    public static bool IsOpen => Current is not null && GlobalVariables.LoadingManager.CurrentScene == SceneIndex.Menu;

    /// <summary>"Press Any Button", and the legal texts that are opened from there.</summary>
    static bool IsAtSplash => splash != null && (splash.isActiveAndEnabled || splash._viewingLegal);

    [After(typeof(MenuManager), nameof(MenuManager.Start))]
    static void Built(MenuManager self)
    {
        manager = self;
        splash = UnityEngine.Object.FindFirstObjectByType<SplashScreen>(FindObjectsInactive.Include);
        isAnnounced = false;
    }

    static void Frame()
    {
        if (!isAnnounced && IsOpen)
        {
            isReady = isAnnounced = true;
            RaiseReady();
            Opened.Raise(0, static (handler, _) => handler());
        }
        else if (isReady && Ready.IsUsed) RaiseReady();
    }

    static void RaiseReady() => Ready.RaiseOnce(0, static (handler, _) => handler());
}
