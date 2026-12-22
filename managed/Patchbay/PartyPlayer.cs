namespace Patchbay;

/// <summary>Somebody in the player's party, see <c>Game.Party</c>.</summary>
/// <param name="Name">The name the game shows. Letters that could format a text are left out.</param>
/// <param name="IsHost">Whether the party is theirs.</param>
/// <param name="IsYou">Whether this is the player at this computer.</param>
public sealed record PartyPlayer(string Name, bool IsHost, bool IsYou);
