namespace HelloStage;

/// <summary>How much the mod says after a song.</summary>
public enum Detail { Nothing, Notes, Everything }

/// <summary>
/// Greets the player and comments on every finished song. It uses only the mod API, no patches, so
/// it survives almost any update of the game.
/// </summary>
public sealed class HelloStageMod : Mod
{
    protected override void OnLoad()
    {
        // Settings appear under "Mods" in the main menu and are saved by themselves. An enum becomes
        // a choice, a bool a switch.
        var greeting = Settings.Bind("greeting", "Have fun on stage!", "Greeting");
        var detail = Settings.Bind("after_song", Detail.Notes, "After a song");

        Game.Ready += () =>
        {
            if (greeting.Value.Length > 0) Game.UI.Toast("Hello!", greeting);
        };

        // Handlers are removed by themselves when the mod is switched off.
        Game.Songs.Finished += result =>
        {
            if (detail.Value == Detail.Nothing) return;
            if (!result.Completed)
            {
                Game.UI.Toast("Next time!");
                return;
            }
            // The game shows the points itself, so this says what it does not.
            string text = $"{result.Score.NotesHit:N0} of {result.Score.NotesTotal:N0} notes hit";
            if (detail.Value == Detail.Everything) text += $" in {result.Song.Title} by {result.Song.Artist}";
            Game.UI.Toast("Well played", text);
        };

        Log.Info($"{Info.Name} {Info.Version} is ready");
    }
}
