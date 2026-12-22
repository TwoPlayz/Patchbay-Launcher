namespace Patchbay.Internal;

/// <summary>Who is in the party, for mods. The runtime reads it from the game.</summary>
internal static class PartyPlayers
{
    public static readonly HandlerList<Action> Changed = new("Game.Party.Changed");

    /// <summary>The player at this computer first. Empty outside of a party.</summary>
    public static IReadOnlyList<PartyPlayer> Current { get; private set; } = [];

    /// <summary>False if the party cannot be read in this version of the game.</summary>
    public static bool IsKnown { get; private set; }

    public static void Set(IReadOnlyList<PartyPlayer>? players)
    {
        IsKnown = players is not null;
        if (Current.SequenceEqual(players ?? [])) return;
        Current = players ?? [];
        Changed.Raise(0, static (handler, _) => handler());
    }
}
