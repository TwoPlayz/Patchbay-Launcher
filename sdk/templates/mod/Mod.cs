using RebirthClient.Common.Loading;

namespace {{Namespace}};

/// <summary>The mod itself. Patchbay creates it once, on the first frame of the game.</summary>
public sealed class {{Name}}Mod : Mod
{
    static Setting<bool> logLoading = null!;

    protected override void OnLoad()
    {
        // The player finds this under "Mods" in the main menu.
        logLoading = Settings.Bind("log_loading", true, "Write what the game is loading to the log");
        Log.Info("Hello, STAGE TOUR!");
    }

    // Your first patch. It runs after the game changed the text at the bottom of its loading screen.
    // Parameters are found by name: these two are those of the game's method.
    [After(typeof(LoadingScreen), nameof(LoadingScreen.UpdateStatusText))]
    static void AfterStatusChanged(string localizationKey, bool isInitialLoad)
    {
        if (logLoading) Patchbay.Log.Info($"loading {localizationKey}, first time: {isInitialLoad}");
    }
}
