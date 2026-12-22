namespace Patchbay.Internal;

/// <summary>
/// What a mod would like to have but must not do itself. The player is asked in a window of the
/// launcher, because a mod could press every button that is inside of the game.
/// </summary>
internal static class Suggestions
{
    public static readonly GameGroup Group = new("Game.UI.AskToInstall and AskToOpen", static () => [typeof(Suggestions)], needs: WaitPage.Group);

    const string Title = "A question", Text = "Look at the window of Patchbay.";
    /// <summary>After so many times "no", a mod is not heard any more until the next start.</summary>
    const int Refusals = 3;

    static readonly Dictionary<ModLog, int> Refused = [];
    static bool isAsking;

    /// <returns>Whether that mod runs now.</returns>
    public static Task<bool> Install(ModLog? mod, string id, string reason) => Ask(mod, async name =>
    {
        if (IsRunning(id)) return true;
        if (Wishes.Suggest is not { } suggest) return false;
        var work = suggest(id, name, reason);
        // Whoever goes back in the game can still answer.
        await WaitPage.Run(Title, Text, _ => work);
        var change = await work;
        if (change == ModChange.No) return false;
        if (change.Problem is { } problem) _ = Game.UI.Message(name, problem);
        else if (change.Note.Length > 0) _ = Game.UI.Message(name, change.Note);
        return IsRunning(id);
    });

    /// <returns>Whether the page was opened.</returns>
    public static Task<bool> Open(ModLog? mod, string address, string reason)
    {
        string page = PageAddress.Check(address);
        return Ask(mod, async name =>
        {
            if (Wishes.Open is not { } open) return false;
            var work = open(page, name, reason);
            await WaitPage.Run(Title, Text, _ => work);
            return await work;
        });
    }

    static bool IsRunning(string id) => ModCatalog.All.Any(report => report.Info.Id == id && report.State == ModState.Running);

    static async Task<bool> Ask(ModLog? mod, Func<string, Task<bool>> ask)
    {
        var report = ModCatalog.All.FirstOrDefault(report => report.Host is { } host && host.Log == mod);
        if (report is null || mod is null || !Group.IsAvailable) return false;
        // Nobody wants a window in front of a song.
        while (isAsking || Menus.Current is null || Menus.IsInSong) await MainThread.NextFrame();
        if (Refused.GetValueOrDefault(mod) >= Refusals) return false;
        isAsking = true;
        try
        {
            bool isDone = await ask(report.Info.Name);
            if (!isDone) Refused[mod] = Refused.GetValueOrDefault(mod) + 1;
            return isDone;
        }
        finally
        {
            isAsking = false;
        }
    }
}
