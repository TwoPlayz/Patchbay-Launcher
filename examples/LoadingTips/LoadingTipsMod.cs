using RebirthClient.Common.Loading;

namespace LoadingTips;

/// <summary>Shows a tip on the loading screen instead of what the game is loading.</summary>
public sealed class LoadingTipsMod : Mod
{
    static readonly string[] Tips =
    [
        "Calibrate again if you use another screen.",
        "Slow a hard part down in Training.",
        "Look at the notes far away, not at the next one.",
        "Stretch your fingers between two songs.",
        "A song you like is easier to learn than an easy song.",
    ];

    static Setting<bool> enabled = null!;
    static int current = Random.Shared.Next(Tips.Length);

    protected override void OnLoad()
    {
        enabled = Settings.Bind("enabled", true, "Show tips on the loading screen");
        // The game shows its loading screen twice for one song, so that is no sign for the next tip.
        // These two come when the loading is over.
        Game.Songs.Started += _ => NextTip();
        Game.Menu.Opened += NextTip;
    }

    static void NextTip() => current = (current + 1) % Tips.Length;

    // The game calls this method once for each step of loading. "After" lets it do its work first,
    // so the game's own text is already there and is only covered.
    //
    // `self` is the object the method was called on. `isInitialLoad` is a parameter of the method:
    // while the game starts, its own messages are more useful than a tip.
    [After(typeof(LoadingScreen), nameof(LoadingScreen.UpdateStatusText))]
    static void ShowTip(LoadingScreen self, bool isInitialLoad)
    {
        if (enabled && !isInitialLoad) self._statusText.text = $"Tip: {Tips[current]}";
    }
}
