using System.Text.RegularExpressions;

namespace Patchbay.Internal;

/// <summary>What the Mods page says. It does not touch the game, so that it can be tested without it.</summary>
internal static class ModsText
{
    const int NameLimit = 40, DescriptionLimit = 1000;

    public static string Name(ModReport mod) => PlainText.Line(mod.Info.Name, NameLimit);

    /// <summary>In the list. What is as it should be needs no words.</summary>
    public static string Entry(ModReport mod) => mod.State == ModState.Running ? Name(mod) : $"{Name(mod)}\n<size=60%><alpha=#A0>{State(mod)}";

    public static string Subtitle(ModReport mod) => $"Version {PlainText.Line(mod.Info.Version, NameLimit)} - {State(mod)}";

    static string State(ModReport mod) => mod.State switch
    {
        ModState.Running => "running",
        ModState.Resting => "off in this party",
        ModState.Off => "off",
        ModState.Waiting => "starts with the next start of the game",
        _ => "could not be loaded",
    };

    public static string Summary(IReadOnlyCollection<ModReport> mods) => mods.Count == 0 ? "Get some in Patchbay" : $"{mods.Count(static mod => mod.State == ModState.Running)} of {mods.Count} running";

    public static string Description(ModReport mod) => PlainText.Block(mod.Info.Description, DescriptionLimit);

    /// <summary>Who needs the mod, and why it does not run.</summary>
    public static string Details(ModReport mod)
    {
        string side = mod.IsLobby ? "Everyone in the party needs it." : "Only you need it.";
        if (mod.NeededBy.Count > 0) side += $" It came with {string.Join(", ", mod.NeededBy)}.";
        string state = mod switch
        {
            { State: ModState.Failed } => $" It could not be loaded. {mod.Problem}",
            { State: ModState.Resting } => PartyStatus.Problems.FirstOrDefault(problem => problem.Mod == mod.Info.Id) is { } problem
                ? $" {problem.Text}."
                : " It is off until Patchbay knows the mods of everyone in the party.",
            { State: ModState.Off } => " Turn it on in Patchbay to use it.",
            { AfterRestart: { } later } => $" {later}",
            _ => "",
        };
        return PlainText.Block(side + state, DescriptionLimit);
    }

    /// <summary>What a setting is about. The name in the file is only for authors who gave no description.</summary>
    static string Name(Setting setting) => PlainText.Line(setting.Description.Length > 0 ? setting.Description : setting.Key, 60);

    /// <summary>Beside its control, which shows the host's value, or else the player's own.</summary>
    public static string Label(Setting setting) => setting.IsFromHost ? $"{Name(setting)} (from the host)" : setting.IsWaiting ? $"{Name(setting)} (waiting for the party)" : Name(setting);

    /// <summary>A setting without a control.</summary>
    public static string Free(Setting setting) => $"{Label(setting)}: {PlainText.Line(setting.ToString()!, NameLimit)}\n<size=75%><alpha=#A0>To change it, close the game, open the folder of this mod in Patchbay and edit settings.toml.";

    /// <summary>The choices have names from the code of the mod: "ColorBlind" is "Color blind" for players.</summary>
    public static string Choice(string name) =>
        PlainText.Line(Regex.Replace(name, @"(?<=\p{Ll})\p{Lu}(?=\p{Ll})", static letter => $" {letter.Value.ToLowerInvariant()}"), NameLimit);

    /// <summary>One toast for all mods that could not be loaded, or null.</summary>
    public static (string Title, string Text)? Failures(IEnumerable<ModReport> mods)
    {
        var failed = mods.Where(static mod => mod.State == ModState.Failed).ToList();
        return failed.Count switch
        {
            0 => null,
            1 => ($"{failed[0].Info.Name} could not be loaded", "Open Mods in the main menu to see why."),
            _ => ($"{failed.Count} mods could not be loaded", "Open Mods in the main menu to see why."),
        };
    }
}
