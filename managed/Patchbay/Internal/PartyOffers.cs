namespace Patchbay.Internal;

/// <summary>How to get a mod of the host.</summary>
internal enum OfferState
{
    /// <summary>It is installed, but switched off.</summary>
    Off,
    /// <summary>The store has it.</summary>
    Store,
    /// <summary>Only the host has it, as a file.</summary>
    Local,
    /// <summary>It cannot be used here.</summary>
    Refused,
}

/// <param name="Id">The mod's id.</param>
/// <param name="Name">For the player.</param>
/// <param name="Version">The one the host has.</param>
/// <param name="State">How to get it.</param>
/// <param name="Reason">Why it cannot be used, or empty.</param>
/// <param name="Warnings">What the player should know before it is installed, such as the sites it connects to.</param>
internal sealed record OfferedMod(string Id, string Name, string Version, OfferState State, string Reason, IReadOnlyList<string> Warnings)
{
    public bool IsAvailable => State is OfferState.Off or OfferState.Store;
}

/// <summary>What the host of the party plays with and this player does not have.</summary>
/// <param name="Host">Name of the host.</param>
/// <param name="Mods">The mods.</param>
/// <param name="Also">What installing them would change about other mods, one sentence each.</param>
/// <param name="DownloadSize">In bytes.</param>
/// <param name="Problem">Why nobody knows how to get them, or null.</param>
internal sealed record PartyOffer(string Host, IReadOnlyList<OfferedMod> Mods, IReadOnlyList<string> Also, long DownloadSize, string? Problem);

/// <summary>Lets the menus ask the player about the mods of a party. Everything here happens on the main thread.</summary>
internal static class PartyOffers
{
    /// <summary>What the player should be asked now, or null.</summary>
    public static PartyOffer? Current { get; private set; }

    /// <summary>Installs what is available of <see cref="Current"/>.</summary>
    public static Func<Task<ModChange>>? Install;

    public static event Action? Changed;

    public static void Set(PartyOffer? offer)
    {
        if (Current == offer) return;
        Current = offer;
        Changed?.Invoke();
    }
}
