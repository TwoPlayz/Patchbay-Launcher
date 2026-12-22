using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>What the host of a party has and this player does not.</summary>
/// <param name="Tag">Stands for the host in this party.</param>
/// <param name="Host">The host's name.</param>
/// <param name="Mods">As <c>id@version#build</c>, separated by commas.</param>
internal sealed record HostMods(string Tag, string Host, string Mods)
{
    public string[] All => Mods.Split(',');
}

/// <summary>
/// Switches lobby mods off while somebody in the party does not have them, and says who. While they
/// are on, the host's settings count. It never changes anything during a song: what counts is fixed
/// when the song starts loading.
/// </summary>
internal sealed class PartyMods
{
    /// <summary>Seconds between two looks for new names and for what the player should be told.</summary>
    const float Pause = 1;
    /// <summary>So long a friend's texts may need to arrive before anybody is called silent, and so long all may need to agree.</summary>
    const float Patience = 12, PatienceToAgree = 30;
    const string Image = "RebirthClient.Common.dll";
    const string Loading = "RebirthClient.Common.Loading";
    const string Routines = "System.Collections.Generic.List`1";

    static readonly ModLog Log = new("party");

    readonly ModLoader loader;
    readonly IPresence presence;
    readonly Func<bool, Party?> read;
    Dictionary<string, PartyMod> mods = [];
    /// <summary>Those of the mods whose names fit into the texts.</summary>
    PartyMod[] fitting = [];
    /// <summary>The lobby mods, and client mods that need one.</summary>
    ModEntry[] lobbyMods = [];
    /// <summary>Null before the mods are loaded, and if this does not work.</summary>
    PartyCheck? check;
    Party? party;
    (bool, Agreement?, bool, IReadOnlyCollection<string>)? applied;
    // The first look comes after a second, when the game has set itself up.
    float untilNextLook = Pause, sinceChange;
    bool playing, broken, failed;

    /// <summary>
    /// Has to be created before the mods are loaded, so that it looks at the party before their
    /// patches on the start of a song run.
    /// </summary>
    /// <param name="loader">Will load the mods.</param>
    public PartyMods(ModLoader loader)
    {
        this.loader = loader;
        presence = Presence();
        read = Reader();
    }

    /// <summary>Another one for tests.</summary>
    public static Func<IPresence> NewPresence = static () => new SteamPresence();

    static IPresence Presence()
    {
        try
        {
            return NewPresence();
        }
        catch (Exception exception)
        {
            Log.Info($"Mods cannot be compared with friends: {exception.Message}");
            return new NoPresence();
        }
    }

    Func<bool, Party?> Reader()
    {
        try
        {
            var room = new GameRoom();
            Hook($"{Loading}.LoadingRoutineHelpers.EnqueueGameplayScene({Routines}, {Loading}.GameplayParameters)", PatchKind.Before, SongStarts);
            Hook($"{Loading}.LoadingRoutineHelpers.EnqueueMenuScene({Routines})", PatchKind.After, SongIsOver);
            return room.Read;
        }
        catch (Exception exception)
        {
            Log.Error($"Lobby mods stay off, because Patchbay cannot see who is in a party in this version of the game: {exception.Message}");
            return static _ => Unknown;
        }
    }

    static readonly Party Unknown = new("", "", [new PartyMember("", "another player")]);

    static void Hook(string method, PatchKind kind, Action action) =>
        PatchChain.Add(Engine.Method(Image, method), new Patch(kind, method, Log, Priority.First, (ref CallState state, int next) =>
        {
            action();
            return Flow.Continue;
        }, isEssential: true));

    /// <summary>From the moment a song is loaded until the menu is back.</summary>
    public bool IsPlaying => playing;

    public bool IsInParty => party is not null;

    /// <summary>The own mods as the others see them.</summary>
    public IEnumerable<string> Own => fitting.Where(static mod => mod.IsWanted).Select(static mod => mod.Text);

    /// <summary>What this player lacks, or null if there is nothing or if the host's mods cannot be seen.</summary>
    public HostMods? HostMods => check is { HostOnly.Count: > 0 } && party?.Others.FirstOrDefault(member => member.Tag == party.Host) is { } host
        ? new HostMods(host.Tag, host.Name, string.Join(',', check.HostOnly)) : null;

    /// <summary>
    /// Called when the mods are loaded, and again when that has changed. If this
    /// fails, lobby mods are off.
    /// </summary>
    public void Update()
    {
        if (failed)
        {
            SwitchOff();
            return;
        }
        try
        {
            lobbyMods = [.. loader.Loaded.Where(static entry => entry.Party.Length > 0)];
            var all = lobbyMods.SelectMany(entry => entry.Party).Distinct().Select(Described).OrderByDescending(static mod => mod.IsWanted).ThenBy(static mod => mod.Id, StringComparer.Ordinal).ToList();
            fitting = PartyRecord.Fitting(all, mod => mod.Text);
            if (fitting.Length < all.Count)
                Log.Warn($"There are too many lobby mods to compare. In parties, these stay off: {string.Join(", ", all.Skip(fitting.Length).Select(mod => mod.Id))}");
            mods = all.ToDictionary(mod => mod.Id);
            if (check is null)
            {
                check = new PartyCheck(presence, fitting);
                return;
            }
            check.Use(fitting);
            if (applied is null) return;
            // Before the next frame, so that a new lobby mod does not run without the others.
            (applied, untilNextLook) = (null, 0);
            Tick(0);
        }
        catch (Exception exception)
        {
            Fail(exception);
        }
    }

    PartyMod Described(string id)
    {
        var entry = loader.Loaded.First(entry => entry.Id == id);
        // Only a lobby mod shares its settings. A library it needs belongs to other mods as well.
        return new PartyMod(id, entry.Version, entry.Files, entry.Party.Contains(id) ? loader.Settings(id) : null) { IsWanted = loader.IsOn(id) };
    }

    /// <summary>Without a comparison no lobby mod may run.</summary>
    void Fail(Exception exception)
    {
        Log.Error("Lobby mods are off, because Patchbay cannot compare them with friends", exception);
        (check, failed) = (null, true);
        SwitchOff();
        foreach (var mod in mods.Values) mod.Settings?.Agree(null, false);
    }

    void SwitchOff() => loader.Suspend([.. loader.Loaded.Where(static entry => entry.Party.Length > 0).Select(static entry => entry.Id)], []);

    /// <summary>Called every frame.</summary>
    public void Tick(float seconds) => Guarded(check =>
    {
        sinceChange += seconds;
        untilNextLook -= seconds;
        bool isTime = untilNextLook <= 0;
        // Before the first look the game is still setting itself up.
        if (!isTime && applied is null) return;
        check.Tick(Read(withNames: isTime), seconds);
        if (!playing) Apply(check, isTime);
        if (isTime) untilNextLook = Pause;
    });

    void SongStarts()
    {
        // Somebody may have joined since the last frame. A song after this one goes through here again.
        if (MainThread.IsCurrent)
            Guarded(check =>
            {
                check.SongStarts(Read(withNames: false));
                Apply(check, withProblems: true);
            });
        playing = true;
    }

    void SongIsOver()
    {
        playing = false;
        Guarded(static check => check.SongEnds());
    }

    void Guarded(Action<PartyCheck> action)
    {
        if (check is null) return;
        try
        {
            action(check);
        }
        catch (Exception exception)
        {
            Fail(exception);
        }
    }

    Party? Read(bool withNames)
    {
        Party? now;
        try
        {
            now = read(withNames);
            broken = false;
        }
        catch (Exception exception)
        {
            if (!broken) Log.Error("The party could not be read", exception);
            broken = true;
            now = Unknown;
        }
        if (now is null != party is null || now is not null && !now.Others.SequenceEqual(party!.Others)) sinceChange = 0;
        if (now != party || !PartyPlayers.IsKnown) PartyPlayers.Set(Players(now));
        return party = now;
    }

    /// <summary>For mods that show who plays. Null if nobody knows.</summary>
    static IReadOnlyList<PartyPlayer>? Players(Party? party) => party is null ? [] : party == Unknown ? null
        : [new PartyPlayer(party.MyName, party.Host == party.Me, IsYou: true), .. party.Others.Select(member => new PartyPlayer(member.Name, member.Tag == party.Host, IsYou: false))];

    /// <summary>Lets the mods follow what the players agreed on.</summary>
    void Apply(PartyCheck check, bool withProblems)
    {
        var counting = check.Counting;
        if (applied == counting && !withProblems) return;
        var off = lobbyMods.Where(entry => !entry.Party.All(check.MayUse)).ToList();
        if (applied != counting)
        {
            applied = counting;
            var on = lobbyMods.Except(off).ToList();
            // Not every one of them is compared itself, and only those that are share settings.
            ModSettings? Settings(ModEntry entry) => mods.GetValueOrDefault(entry.Id)?.Settings;
            // All values first, because a handler may read a setting of another mod. A mod that is
            // being switched off still has the values it has worked with.
            foreach (var entry in on)
                Settings(entry)?.Agree(check.Agreed?.Mods.GetValueOrDefault(entry.Id) is { } values ? PartyRecord.Values(values) : null, !check.IsHost);
            loader.Suspend([.. off.Select(entry => entry.Id)], [.. check.Agreed?.Mods.Keys ?? []]);
            foreach (var entry in off) Settings(entry)?.Agree(null, false);
            foreach (var entry in on) Settings(entry)?.Announce();
        }
        if (withProblems) Report([.. off.Where(entry => loader.IsOn(entry.Id)).Select(entry => Reason(check, entry)).OfType<PartyProblem>()]);
    }

    /// <summary>Why a mod is off, or null while the players are still finding out.</summary>
    PartyProblem? Reason(PartyCheck check, ModEntry entry)
    {
        PartyProblem Problem(string text, string? anonymous = null) => new(entry.Id, $"{entry.Name} is off: {text}", $"{entry.Name} is off in this party: {anonymous ?? text}");

        if (check.Missing.Count > 0) return Problem($"this song is played with {string.Join(", ", check.Missing)}, which you do not have like this");
        if (check.IsSongUnknown) return Problem("you came into a running song, and Patchbay does not know yet what it is played with");
        if (entry.Party.Any(id => !fitting.Contains(mods[id]))) return Problem("there are too many lobby mods to compare");
        if (entry.Party.FirstOrDefault(check.Unsendable.Contains) is { } unsendable)
            return Problem($"the settings of {mods[unsendable].Id} are too long or not valid, so they cannot be sent to the others");
        var differences = check.Differences.Where(difference => entry.Party.Contains(difference.Mod)).ToList();
        if (differences.Count > 0)
        {
            var reasons = differences.Select(difference => (difference.Member.Name, Text: Difference(entry, difference))).ToList();
            return Problem(string.Join(", ", reasons.Select(reason => $"{reason.Name} {reason.Text}")),
                $"somebody {string.Join(", somebody ", reasons.Select(reason => reason.Text).Distinct())}");
        }
        if (check.Silent.Count > 0)
        {
            // A guest is not always friends with the other guests, so only the host's silence says something at once.
            var silent = check.Silent.Where(member => check.IsHost || member.Tag == party?.Host).DefaultIfEmpty(check.Silent[0]);
            return sinceChange < Patience ? null
                : Problem($"Patchbay cannot see the mods of {string.Join(", ", silent.Select(member => member.Name))}", "the mods of somebody cannot be seen");
        }
        return sinceChange < PatienceToAgree ? null
            : Problem(check.IsHost ? "not everybody has confirmed it yet"
                : "the host could not agree on it with everybody. Everyone has to be a Steam friend of the host, and the mod must not have too many changed settings");
    }

    string Difference(ModEntry entry, PartyDifference difference)
    {
        var mod = loader.Loaded.First(mod => mod.Id == difference.Mod);
        string what = mod == entry ? "" : mod.Name + " ";
        return difference.Version is not { } version ? $"does not have {(mod == entry ? "it" : mod.Name)}"
            : version == mod.Version ? $"has a different build of {(mod == entry ? "it" : mod.Name)}"
            : $"has {what}{version} instead of {mod.Version}";
    }

    static void Report(IReadOnlyList<PartyProblem> problems)
    {
        if (problems.SequenceEqual(PartyStatus.Problems)) return;
        // Logs are shown to strangers when somebody asks for help, so they do not name friends.
        foreach (var problem in problems.Except(PartyStatus.Problems)) Log.Info(problem.Anonymous);
        PartyStatus.Set(problems);
    }
}
