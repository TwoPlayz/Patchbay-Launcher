using Patchbay.Internal;

namespace Patchbay;

public static partial class Game
{
    /// <summary>Who plays together over the internet. This only looks: parties are made in the game's own menu.</summary>
    public static class Party
    {
        /// <summary>False if this group does not fit the installed version of the game, and in the first second after the start.</summary>
        public static bool IsAvailable => PartyPlayers.IsKnown;

        /// <summary>Whether the player is in a party, maybe alone.</summary>
        public static bool IsOpen => Players.Count > 0;

        /// <summary>Whether the player is the host of a party.</summary>
        public static bool IsHost => Players is [{ IsHost: true }, ..];

        /// <summary>Everybody in the party, with the player at this computer first. Empty outside of a party.</summary>
        public static IReadOnlyList<PartyPlayer> Players => PartyPlayers.Current;

        /// <summary>Somebody came or left, there is another host, or a name has arrived.</summary>
        public static event Action Changed { add => PartyPlayers.Changed.Add(value); remove => PartyPlayers.Changed.Remove(value); }
    }
}
