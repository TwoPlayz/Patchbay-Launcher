namespace Patchbay.Internal;

/// <summary>Why a lobby mod is switched off.</summary>
/// <param name="Mod">The mod's id.</param>
/// <param name="Text">For the player, with the names of friends.</param>
/// <param name="Anonymous">The same without names, for the log.</param>
internal sealed record PartyProblem(string Mod, string Text, string Anonymous);

/// <summary>What the player should know about lobby mods in the current party.</summary>
internal static class PartyStatus
{
    public static IReadOnlyList<PartyProblem> Problems { get; private set; } = [];

    /// <summary>Raised on the main thread.</summary>
    public static event Action? Changed;

    public static void Set(IReadOnlyList<PartyProblem> problems)
    {
        Problems = problems;
        Changed?.Invoke();
    }
}
