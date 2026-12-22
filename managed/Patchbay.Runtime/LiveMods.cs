using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>
/// Brings mods while the game runs: for a party whose host has lobby mods this player lacks, and when a
/// mod asks for another one. The launcher does the work and says which mods are there then.
/// </summary>
internal sealed class LiveMods
{
    /// <summary>Seconds the host's mods have to stay the same before anybody is asked about them.</summary>
    const float Settled = 2;
    const string Busy = "Patchbay is still busy with another mod. Try it again in a moment.";

    static readonly ModLog Log = new("runtime");

    readonly ILauncher? launcher;
    readonly ModLoader loader;
    readonly PartyMods party;
    /// <summary>What the host has and this player does not.</summary>
    HostMods? needs;
    /// <summary>What the player was asked about already in this party.</summary>
    readonly HashSet<string> told = [];
    float since;
    bool isBusy;

    /// <param name="launcher">Null if mods can only be changed before the start.</param>
    /// <param name="loader">Has loaded the mods.</param>
    /// <param name="party">Compares them.</param>
    public LiveMods(ILauncher? launcher, ModLoader loader, PartyMods party)
    {
        this.launcher = launcher;
        this.loader = loader;
        this.party = party;
        PartyOffers.Install = launcher is null ? null : Install;
        Wishes.Suggest = launcher is null ? null : (id, by, reason) => Change(new Ask("suggest") { Mod = id, By = by, Reason = reason });
        Wishes.Open = launcher is null ? null : Open;
    }

    async Task<bool> Open(string address, string by, string reason)
    {
        try
        {
            var answer = await launcher!.Ask(new Ask("open") { Address = address, By = by, Reason = reason });
            if (answer.Problem is { } problem) Log.Warn($"The page was not opened: {problem}");
            return answer.Agreed;
        }
        catch (Exception exception)
        {
            Log.Error("The page was not opened", exception);
            return false;
        }
    }

    async Task<ModChange> Install()
    {
        if (needs is not { } wanted || PartyOffers.Current is not { } offer) return new ModChange("The party has changed. Nothing was installed.");
        var change = await Change(AskFor("get", wanted));
        // It can be tried again then.
        if (change.Problem is not null) return change;
        PartyOffers.Set(null);
        // The version is right, but only now it is known whether it is the same build.
        var other = offer.Mods.Where(mod => mod.IsAvailable && Find(mod.Id) is { State: ModState.Running or ModState.Resting, AfterRestart: null }
            && !party.Own.Intersect(wanted.All).Any(text => PartyRecord.Id(text) == mod.Id)).Select(static mod => mod.Name).ToList();
        return other.Count == 0 ? change : new ModChange($"{wanted.Host} has another build of {string.Join(", ", other)} than you. Ask them for the file.");
    }

    async Task<ModChange> Change(Ask ask)
    {
        if (isBusy) return new ModChange(Busy);
        isBusy = true;
        try
        {
            var before = ModCatalog.All;
            var answer = await launcher!.Ask(ask);
            if (answer.Problem is { } problem) return new ModChange(problem);
            if (answer.Now is not { } now) return ask.Kind == "suggest" ? ModChange.No : new ModChange("The launcher did not say what has changed.");
            // Nothing changes during a song.
            while (party.IsPlaying) await MainThread.NextFrame();
            loader.Follow(now);
            party.Update();
            ModCatalog.Set(loader.Reports(now));
            // Not again what the player was told with another change.
            var later = ModCatalog.All.Where(mod => mod.AfterRestart is { } text && !before.Any(old => old.Info.Id == mod.Info.Id && old.AfterRestart == text))
                .Select(static mod => $"{mod.Info.Name}: {mod.AfterRestart}");
            return new ModChange(null, string.Join('\n', [.. answer.Also, .. later]));
        }
        catch (Exception exception)
        {
            Log.Error("The mods could not be changed", exception);
            return new ModChange("Patchbay could not do it. The log says why.");
        }
        finally
        {
            isBusy = false;
        }
    }

    static ModReport? Find(string id) => ModCatalog.All.FirstOrDefault(mod => mod.Info.Id == id);

    /// <summary>Called every frame, after the party was compared.</summary>
    public void Tick(float seconds)
    {
        if (party.IsPlaying) return;
        if (!party.IsInParty) told.Clear();
        var now = party.HostMods;
        if (now != needs)
        {
            (needs, since) = (now, 0);
            PartyOffers.Set(null);
        }
        since += seconds;
        if (needs is null || isBusy || since < Settled || needs.All.All(told.Contains)) return;
        told.UnionWith(needs.All);
        _ = Look(needs);
    }

    static Ask AskFor(string kind, HostMods needs) => new(kind) { Mods = needs.All.ToDictionary(PartyRecord.Id, PartyRecord.Version) };

    async Task Look(HostMods wanted)
    {
        isBusy = true;
        PartyOffer offer;
        try
        {
            offer = launcher is null
                ? Unknown(wanted, "Get them in Patchbay before you start the game.")
                : Read(wanted, await launcher.Ask(AskFor("look", wanted)));
        }
        catch (Exception exception)
        {
            Log.Error("Patchbay could not look for the mods of the party", exception);
            offer = Unknown(wanted, "Patchbay could not look for them. The log says why.");
        }
        finally
        {
            isBusy = false;
        }
        // Meanwhile the party may be another one, or the host has changed something.
        if (wanted == needs && offer.Mods.Count > 0) PartyOffers.Set(offer);
    }

    static PartyOffer Unknown(HostMods wanted, string problem) =>
        new(wanted.Host, [.. wanted.All.Select(static mod => new OfferedMod(PartyRecord.Id(mod), PartyRecord.Id(mod), PartyRecord.Version(mod), OfferState.Local, "", []))], [], 0, problem);

    static PartyOffer Read(HostMods wanted, Answer answer) => answer.Problem is { } problem ? Unknown(wanted, problem)
        : new(wanted.Host, [.. answer.Offers.Select(Read)], answer.Also, answer.DownloadSize, null);

    static OfferedMod Read(Offer offer)
    {
        var (state, reason) = offer.State switch
        {
            "off" => (OfferState.Off, ""),
            "store" => (OfferState.Store, ""),
            "refused" => (OfferState.Refused, offer.Reason ?? ""),
            "here" => Find(offer.Id) switch
            {
                // It was switched on in the launcher while the game was running.
                null or { State: ModState.Off } => (OfferState.Off, ""),
                { State: ModState.Failed } => (OfferState.Refused, "It could not be loaded. The Mods page says why."),
                { AfterRestart: { } later } => (OfferState.Refused, later),
                // The same version, but another build, which no store has.
                _ => (OfferState.Local, "You have another build of it."),
            },
            _ => (OfferState.Local, ""),
        };
        return new OfferedMod(offer.Id, offer.Name, offer.Version, state, reason, offer.Warnings);
    }
}
