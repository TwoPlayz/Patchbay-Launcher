namespace Patchbay.Internal;

internal enum ModState
{
    Running,
    /// <summary>A lobby mod that somebody in the party does not have, or a mod that needs one.</summary>
    Resting,
    Failed,
    /// <summary>The player has switched it off in the launcher.</summary>
    Off,
    /// <summary>It is on, but it can only be loaded when the game starts.</summary>
    Waiting,
}

/// <summary>A mod of this instance as the player should see it.</summary>
/// <param name="Info">Who it is.</param>
/// <param name="IsLobby">Whether everyone in a party needs it.</param>
/// <param name="Host">What belongs to it, if it has code and was loaded.</param>
/// <param name="Problem">Why it could not be loaded, or null.</param>
internal sealed record ModReport(ModInfo Info, bool IsLobby, ModHost? Host, string? Problem)
{
    /// <summary>The picture in its package, or null if there is none.</summary>
    public string? Icon { get; init; }

    /// <summary>Names of the mods it is only here for.</summary>
    public IReadOnlyList<string> NeededBy { get; init; } = [];

    public bool IsOff { get; init; }

    public bool IsLoaded { get; init; } = true;

    /// <summary>What the next start of the game changes about it, or null.</summary>
    public string? AfterRestart { get; init; }

    public ModState State => IsOff ? ModState.Off
        : Problem is not null ? ModState.Failed
        : !IsLoaded ? ModState.Waiting
        : Mods.Suspended.Contains(Info.Id) ? ModState.Resting
        : ModState.Running;
}

/// <summary>All mods of this instance: first those that are on, in load order, then those that are off.</summary>
internal static class ModCatalog
{
    public static IReadOnlyList<ModReport> All { get; private set; } = [];

    /// <summary>Raised on the main thread when mods came while the game runs.</summary>
    public static event Action? Changed;

    public static void Set(IReadOnlyList<ModReport> mods)
    {
        All = mods;
        Changed?.Invoke();
    }
}

/// <summary>How a change of the mods went.</summary>
/// <param name="Problem">Why nothing was changed, for the player, or null.</param>
/// <param name="Note">What else the player should know. Empty if there is nothing.</param>
internal sealed record ModChange(string? Problem, string Note = "")
{
    /// <summary>The player was asked and did not want it.</summary>
    public static readonly ModChange No = new(null, "The player said no.");
}

/// <summary>What a mod can ask the player for. Null if there is no launcher that could ask. Used on the main thread.</summary>
internal static class Wishes
{
    /// <summary>
    /// Asks the player for a mod: the id of the one it would like to have, its name and its reason. Then
    /// installs that one or switches it on.
    /// </summary>
    public static Func<string, string, string, Task<ModChange>>? Suggest;

    /// <summary>Asks the player for a mod whether to open a page: the address, its name and its reason.</summary>
    public static Func<string, string, string, Task<bool>>? Open;
}
