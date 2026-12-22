using System.Globalization;

namespace Patchbay.Internal;

/// <summary>What the player is asked about the mods of a party. It does not touch the game, so that it can be tested without it.</summary>
internal static class PartyText
{
    const int NamesLimit = 4;

    /// <summary>The question for an offer. "Install" is only there if something can be installed.</summary>
    public static (string Text, string Yes, string No, bool CanInstall) Ask(PartyOffer offer)
    {
        string host = offer.Host.Length > 0 ? offer.Host : "The host";
        var ready = offer.Mods.Where(static mod => mod.IsAvailable).ToList();
        if (offer.Problem is { } problem) return ($"{host} plays with {Names(offer.Mods)}. {problem}", "Stay", "Leave party", false);
        string others = Others(offer);
        if (ready.Count == 0) return (others, "Stay", "Leave party", false);

        var lines = new List<string> { $"{host} plays with {Names(ready)}. Install {(ready.Count == 1 ? "it" : "them")} to play together{Size(offer.DownloadSize)}." };
        lines.AddRange(ready.SelectMany(static mod => mod.Warnings.Select(warning => $"{mod.Name}: {warning}")).Distinct());
        lines.AddRange(offer.Also);
        if (others.Length > 0) lines.Add(others);
        return (string.Join('\n', lines), "Install", "Leave party", true);
    }

    /// <summary>The mods that cannot be installed, and what to do about them. Empty if there are none.</summary>
    public static string Others(PartyOffer offer)
    {
        var lines = new List<string>();
        var local = offer.Mods.Where(static mod => mod.State == OfferState.Local).ToList();
        if (local.Count > 0)
            lines.Add($"{(offer.Host.Length > 0 ? offer.Host : "The host")} has {(local.Count == 1 ? "a local mod" : "local mods")} that the store does not have: {Names(local)}. Ask them for {(local.Count == 1 ? "it" : "them")} to play with {(local.Count == 1 ? "it" : "them")}.");
        lines.AddRange(offer.Mods.Where(static mod => mod.State == OfferState.Refused).Select(static mod => $"{mod.Name} cannot be used here. {mod.Reason}".TrimEnd()));
        return string.Join('\n', lines);
    }

    static string Names(IReadOnlyList<OfferedMod> mods)
    {
        var names = mods.Take(NamesLimit).Select(static mod => mod.Name).ToList();
        if (mods.Count > NamesLimit) names.Add($"{mods.Count - NamesLimit} more");
        return names.Count == 1 ? names[0] : $"{string.Join(", ", names.SkipLast(1))} and {names[^1]}";
    }

    static string Size(long bytes) => bytes switch
    {
        <= 0 => "",
        < 1_000_000 => $" ({Math.Max(1, bytes / 1000)} KB)",
        _ => string.Create(CultureInfo.InvariantCulture, $" ({bytes / 1e6:0.0} MB)"),
    };
}
