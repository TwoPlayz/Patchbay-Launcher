namespace Patchbay.Runtime;

/// <param name="Tag">Stands for the account in this party, see <see cref="PartyRecord.Tag(ReadOnlySpan{byte})"/>.</param>
/// <param name="Name">For messages on this computer.</param>
internal sealed record PartyMember(string Tag, string Name);

/// <summary>The party as the game shows it.</summary>
/// <param name="Me">Tag of the own account, or empty if nothing is known.</param>
/// <param name="Host">Tag of the host, who may be this player.</param>
/// <param name="Others">Everybody else.</param>
/// <param name="IsComplete">False while the player is entering and the game does not know everybody yet.</param>
/// <param name="IsPlaying">Whether the party is in a song.</param>
internal sealed record Party(string Me, string Host, IReadOnlyList<PartyMember> Others, bool IsComplete = true, bool IsPlaying = false)
{
    /// <summary>The name of the own account.</summary>
    public string MyName { get; init; } = "";
}

/// <summary>A mod that somebody does not have like this.</summary>
/// <param name="Member">Who.</param>
/// <param name="Mod">The mod's id.</param>
/// <param name="Version">The version that player has, or null if none. If it is the same one, the build is another.</param>
internal sealed record PartyDifference(PartyMember Member, string Mod, string? Version);

/// <summary>
/// Agrees with the other players of a party on the lobby mods everybody has and on the host's
/// settings. The host compares, because the others may not be friends with each other.
/// </summary>
/// <remarks>
/// <para>
/// Steam needs seconds to bring a text, so nothing may start to count when it arrives. The host
/// suggests an <see cref="Agreement"/>, the guests confirm it, the host names a moment on Steam's
/// clock, the guests confirm that too, and at this moment everybody switches. If the host has not
/// heard everybody some seconds before, it withdraws the suggestion while there is still time for
/// that to arrive, and asks again.
/// </para>
/// <para>
/// What the game itself tells everybody at once needs no text: somebody who joins ends the
/// agreement, a new host drops what the old one has suggested, and a song keeps what counts at its
/// start until it is over.
/// </para>
/// </remarks>
/// <param name="presence">How the players talk.</param>
/// <param name="mods">The own lobby mods and what they need, see <see cref="Use"/>.</param>
internal sealed class PartyCheck(IPresence presence, IReadOnlyList<PartyMod> mods)
{
    /// <summary>Seconds between two looks at the texts of the others.</summary>
    const float Pause = 0.25f, PauseInSong = 5;
    /// <summary>Limits for <see cref="answer"/>.</summary>
    const uint LeastAnswer = 5, MostAnswer = 15;

    readonly FriendRecords friends = new(presence);
    /// <summary>The own mods as they were sent last.</summary>
    string[] sent = [];
    /// <summary>Rounds this player has heard of, and those of them that ended when somebody joined. The host's texts may still show them.</summary>
    readonly HashSet<string> known = [], ended = [];
    Party? party;
    string visit = "";
    /// <summary>What counts, and the host's suggestion: what this player suggests as the host or has confirmed as a guest.</summary>
    Agreement? now, next;
    /// <summary>What was published last without others, see <see cref="Alone"/>.</summary>
    Agreement? alone;
    /// <summary>What counted when the party began to play. The own game may load the song later, and somebody may come before that.</summary>
    Agreement? begun;
    /// <summary>As the host: everybody has confirmed the moment.</summary>
    bool isSettled;
    /// <summary>
    /// As the host: when the others were asked, and how many seconds a text and its answer may need, going
    /// by that. It names a moment twice as long ahead, and decides when half of the time is over.
    /// </summary>
    uint asked, answer = LeastAnswer;
    /// <summary>What a song is played with.</summary>
    (bool IsAlone, Agreement? Agreement)? played;
    /// <summary>The game does not know everybody yet, and: the others are in a song, and this player is not.</summary>
    bool isEntering, joinedSong;
    float untilLook;

    /// <summary>There is nobody to agree with, so all mods may be used.</summary>
    public bool IsAlone => played?.IsAlone ?? HasNoOthers;

    bool HasNoOthers => party is null || party.Others.Count == 0;

    /// <summary>The mods and settings that count, or null if there are none.</summary>
    public Agreement? Agreed => played is { } song ? song.Agreement : IsAlone ? null : now;

    public bool IsHost => party is { Me.Length: > 0 } && party.Me == party.Host;

    /// <summary>All that decides which mods are on with which values. It is equal as long as nothing changes.</summary>
    public (bool, Agreement?, bool, IReadOnlyCollection<string>) Counting => (IsAlone, Agreed, IsHost, Unsendable);

    /// <summary>
    /// Whether a mod may be on. A host who is alone in his party already does without those he could
    /// not tell anybody about, because a friend may come into his song.
    /// </summary>
    public bool MayUse(string id) => Agreed is { } agreed ? agreed.Mods.ContainsKey(id)
        : IsAlone && Find(id) is var mod && mod?.IsWanted != false && (party is null || mod is not null && !Unsendable.Contains(id));

    /// <summary>Players of whom nothing is known: without Patchbay, not a Steam friend, or just not ready yet.</summary>
    public IReadOnlyList<PartyMember> Silent { get; private set; } = [];

    public IReadOnlyList<PartyDifference> Differences { get; private set; } = [];

    /// <summary>Mods whose settings the host cannot send, because they are too long or not valid.</summary>
    public IReadOnlyCollection<string> Unsendable { get; private set; } = [];

    /// <summary>The lobby mods of the host, and what they need, that this player does not have on like this. As <see cref="PartyMod.Text"/>.</summary>
    public IReadOnlyList<string> HostOnly { get; private set; } = [];

    /// <summary>Mods the running song is played with that this player does not have. So the own ones are off.</summary>
    public IReadOnlyList<string> Missing { get; private set; } = [];

    /// <summary>The player entered a running song, or one that started before the game knew the party, and nobody's texts say what it is played with.</summary>
    public bool IsSongUnknown { get; private set; }

    /// <summary>
    /// The player has other mods on now. What counts goes on until the others have heard of it
    /// and agreed on something new, so mods that are off now have to be in the list as well.
    /// </summary>
    public void Use(IReadOnlyList<PartyMod> all) => (mods, untilLook) = (all, 0);

    PartyMod? Find(string id) => mods.FirstOrDefault(mod => mod.Id == id);

    /// <summary>Called every frame, so that what counts changes at the same time for everybody.</summary>
    /// <param name="current">Null outside of a party.</param>
    /// <param name="seconds">Since the last frame.</param>
    public void Tick(Party? current, float seconds)
    {
        Follow(current);
        untilLook -= seconds;
        if (played is null)
        {
            Switch();
            if (HasOthers) friends.Search(party!, seconds);
            if (untilLook <= 0) Look();
        }
        // Steam may have refused a text.
        else if (untilLook <= 0) Write();
        if (untilLook <= 0) untilLook = played is null ? Pause : PauseInSong;
    }

    /// <summary>Somebody without lobby mods looks at the others as well, because the host may have some.</summary>
    bool HasOthers => party is { Me.Length: > 0, Others.Count: > 0 };

    /// <summary>Who joined, left or became the host. The game tells everybody in the same order.</summary>
    void Follow(Party? current)
    {
        // Entering a party can fail before the game knows who is in it.
        if (current is null) isEntering = false;
        if (ReferenceEquals(current, party)) return;
        if (current is null)
        {
            PartyRecord.Remove(presence);
            Enter(null);
            return;
        }
        // While the player is entering, nothing is known about the others, so nothing changes.
        if (!current.IsComplete)
        {
            isEntering = true;
            return;
        }
        if (party is null || isEntering || current.Me != party.Me) Enter(current);
        else
        {
            bool joined = current.Others.Any(member => party.Others.All(other => other.Tag != member.Tag));
            // A friend who comes in the same moment is too late for this song: nobody can start one before all are ready.
            if (current.IsPlaying && !party.IsPlaying) begun = now;
            if (joined || current.Others.Count == 0) End();
            if (current.Host != party.Host || !HasHost(current)) (next, Unsendable) = (null, []);
            joinedSong &= current.IsPlaying;
            party = current;
        }
        untilLook = 0;
    }

    /// <summary>Somebody is new, so nothing counts any more. The host's texts may still say something else.</summary>
    void End()
    {
        ended.UnionWith(known);
        (now, next) = (null, null);
    }

    static bool HasHost(Party party) => party.Me == party.Host || party.Others.Any(member => member.Tag == party.Host);

    void Enter(Party? current)
    {
        (party, now, next, alone, begun, isEntering) = (current, null, null, null, null, false);
        joinedSong = current is { IsPlaying: true };
        visit = PartyRecord.NewRound();
        known.Clear();
        ended.Clear();
        (Silent, Differences, Unsendable, HostOnly) = ([], [], [], []);
    }

    /// <summary>
    /// Lets the next agreement count when its moment has come. Not once the party plays: the others are
    /// in the song already, even if the own game still waits before it loads it.
    /// </summary>
    void Switch()
    {
        if (party is { IsPlaying: true } || next is not { Start: > 0 } || presence.Time < next.Start) return;
        if (IsHost && !isSettled) next = null;
        else (now, next) = (next, null);
        Write();
    }

    /// <summary>A song starts loading. What counts now stays until it is over.</summary>
    public void SongStarts(Party? current)
    {
        // The game may have stood still when the moment came, and this is the first to happen after it.
        Switch();
        Follow(current);
        // Everybody drops what has not started yet, and the host asks again after the song.
        next = null;
        Missing = [];
        var member = joinedSong && !isEntering ? MemberInSong() : null;
        if (isEntering) played = (false, null);
        else if (HasNoOthers) played = (true, Alone());
        else if (member is not null) played = (false, Running(member));
        else played = (false, party!.IsPlaying ? begun : now);
        IsSongUnknown = (isEntering || joinedSong) && !IsAlone && Agreed is null && Missing.Count == 0 && member?.IsPlaying != true;
        Write();
    }

    /// <summary>
    /// Somebody who knows what is played, if this player enters a song that already runs, else null.
    /// All who are in it play with the same, so it need not be the host, who may have come later.
    /// </summary>
    PartyRecord? MemberInSong()
    {
        if (!HasOthers) return null;
        var records = friends.Read(party!);
        if (!records.ContainsKey(party!.Host))
        {
            friends.SearchAll(party);
            records = friends.Read(party);
        }
        var host = records.GetValueOrDefault(party.Host);
        return host is { IsPlaying: true } ? host : records.Values.FirstOrDefault(record => record.IsPlaying) ?? host;
    }

    /// <summary>What a member plays with, or null if this player cannot use it.</summary>
    Agreement? Running(PartyRecord member)
    {
        // If the song has just started, the texts may not say so yet.
        var running = !member.IsPlaying && member.Next is { Start: > 0 } switched && presence.Time >= switched.Start ? switched : member.Now;
        if (running is null || CanUse(running, member)) return running;
        Missing = [.. running.Mods.Keys.Where(id => !HasMod(id, member))];
        return null;
    }

    /// <summary>
    /// What a host without others would play with. Nobody has to agree, but a friend may come into
    /// the song, and he needs to know it as soon as possible.
    /// </summary>
    Agreement? Alone()
    {
        if (!IsHost) return null;
        var own = Suggest([PartyRecord.Seat(party!.Me, visit)]);
        return alone = alone?.HasSameMods(own.Mods) == true ? alone : own;
    }

    /// <summary>The game goes back to its menu.</summary>
    public void SongEnds()
    {
        // Whoever goes back alone may enter the same song again.
        (played, joinedSong, untilLook) = (null, party is { IsPlaying: true }, 0);
        (Missing, IsSongUnknown) = ([], false);
    }

    /// <summary>Reads what the others say and answers.</summary>
    void Look()
    {
        if (party is not { Me.Length: > 0 })
        {
            Silent = party?.Others ?? [];
            return;
        }
        var records = HasOthers ? friends.Read(party) : [];
        if (HasOthers && IsHost) Lead(records);
        // Whoever made an agreement was the host then, so he is a friend of all who are in it. If this player
        // cannot read the new host, that one still knows whether the agreement counts.
        else if ((records.GetValueOrDefault(party.Host) ?? records.Values.FirstOrDefault(record => (record.Now ?? now)?.Members[0] == PartyRecord.Seat(record.Member, record.Visit))) is { } guide)
            FollowHost(guide);
        Write();
        Silent = [.. party.Others.Where(member => !records.ContainsKey(member.Tag))];
        HostOnly = !IsHost && records.TryGetValue(party.Host, out var host) ? [.. host.Mods.Except(sent)] : [];
        Differences = [.. party.Others.Where(member => records.ContainsKey(member.Tag)).SelectMany(member => Compare(member, records[member.Tag]))];
    }

    void Write()
    {
        if (party is not { Me.Length: > 0 }) return;
        if (next is not null) known.Add(next.Round);
        // The list belongs to what is played, so it does not change during a song either.
        if (played is null || sent.Length == 0) sent = [.. mods.Where(mod => mod.IsWanted).Select(mod => mod.Text)];
        var counting = played is { } song ? song.Agreement : HasNoOthers ? Alone() : now;
        string[] leaving = [.. mods.Where(mod => !mod.IsWanted && counting?.Mods.ContainsKey(mod.Id) == true).Select(mod => mod.Text)];
        new PartyRecord(party.Me, visit, played is not null, IsHost ? "" : next?.Key ?? "", sent, leaving, counting, IsHost ? next : null).Write(presence);
    }

    /// <summary>The host's part. Other mods or members start over with a new number, so that an old answer is never taken for a new one.</summary>
    void Lead(Dictionary<string, PartyRecord> records)
    {
        // Somebody left and came back while this game stood still, so it never saw him missing.
        if (now is not null && records.Values.Any(record => !now.Members.Contains(PartyRecord.Seat(record.Member, record.Visit)))) End();
        bool isComplete = party!.Others.All(member => records.ContainsKey(member.Tag));
        bool All(Func<PartyRecord, bool> condition) => isComplete && records.Values.All(condition);
        string[] members = [PartyRecord.Seat(party.Me, visit), .. records.Values.Select(record => PartyRecord.Seat(record.Member, record.Visit))];
        var wish = Suggest(members, mod => All(record => record.Mods.Contains(mod.Text)));
        uint time = presence.Time;

        if (next is not null)
        {
            bool isConfirmed = All(record => record.Confirmed == next.Key);
            isSettled |= next.Start > 0 && isConfirmed;
            if (next.Start > 0 && time + answer >= next.Start)
            {
                // Too late to change anything.
                if (isSettled) return;
                next = null;
            }
            // Other values are no reason to start over: a mod that changes one all the time would never get its turn.
            else if (next.Mods.Count == wish.Mods.Count && next.Mods.Keys.All(wish.Mods.ContainsKey) && members.All(next.Members.Contains))
            {
                if (next.Start > 0 || !isConfirmed || time == 0) return;
                // The clock only knows whole seconds, and both sides look at the texts now and then.
                answer = Math.Clamp(time - asked + 3, LeastAnswer, MostAnswer);
                next = next with { Start = time + 2 * answer, Mods = wish.Mods };
                return;
            }
        }
        // Without everybody's texts nothing new can be agreed on. What counts stays good: a silent player
        // still plays with it, and the game would have shown somebody new.
        bool isFine = !isComplete || (wish.Mods.Count == 0
            ? now is null or { Mods.Count: 0 }
            : now?.HasSameMods(wish.Mods) == true && All(record => record.Now?.Round == now.Round || record.Confirmed == now.Key));
        (next, isSettled, asked) = (isFine ? null : wish, false, time);
    }

    /// <summary>The own mods that fulfil a condition, with the own settings, as far as they can be sent.</summary>
    Agreement Suggest(IReadOnlyList<string> members, Func<PartyMod, bool>? condition = null)
    {
        var suggested = new Dictionary<string, string>();
        var agreement = new Agreement(PartyRecord.NewRound(), uint.MaxValue, members, suggested);
        var unsendable = new List<string>();
        foreach (var mod in mods)
        {
            if (!mod.IsWanted || condition?.Invoke(mod) == false) continue;
            if (mod.Values is { } values)
            {
                suggested.Add(mod.Id, values);
                if (PartyRecord.Fits(agreement)) continue;
                suggested.Remove(mod.Id);
            }
            unsendable.Add(mod.Id);
        }
        if (!unsendable.SequenceEqual(Unsendable)) Unsendable = unsendable;
        return agreement with { Start = 0 };
    }

    /// <summary>The guest's part. The host's texts are newer than what they show is over, so a suggestion that is gone was withdrawn.</summary>
    void FollowHost(PartyRecord host)
    {
        if (next is not null && host.Next?.Round != next.Round && host.Now?.Round != next.Round) next = null;
        if (host.Next is { } offer && offer.Round != now?.Round && offer.Key != next?.Key && IsForMe(offer) && CanUse(offer, host)
            // A moment that is too close cannot be confirmed any more.
            && (offer.Start == 0 || presence.Time + LeastAnswer <= offer.Start))
            next = offer;

        // If the host changes or crashes right at the moment, some have switched and some have not. The new host is right.
        if (now is not null && host.Now?.Round != now.Round && host.Next?.Round != now.Round && !host.Confirmed.StartsWith(now.Round, StringComparison.Ordinal)) now = null;
        if (now is null && host.Now is { } current && IsForMe(current) && CanUse(current, host)) now = current;
    }

    /// <summary>Whether an agreement was made for this visit and for everybody who is here.</summary>
    bool IsForMe(Agreement agreement) => !ended.Contains(agreement.Round) && agreement.Members.Contains(PartyRecord.Seat(party!.Me, visit))
        && party.Others.All(member => agreement.Members.Any(seat => seat.StartsWith(member.Tag, StringComparison.Ordinal)));

    /// <summary>Half of the mods or half of the values would be worse than none.</summary>
    bool CanUse(Agreement agreement, PartyRecord host) =>
        agreement.Mods.All(suggested => HasMod(suggested.Key, host) && Find(suggested.Key)!.Accepts(suggested.Value));

    bool HasMod(string id, PartyRecord host) => Find(id) is { IsWanted: true } mod && host.Mods.Concat(host.Leaving).Contains(mod.Text);

    IEnumerable<PartyDifference> Compare(PartyMember member, PartyRecord record)
    {
        foreach (var mod in mods.Where(mod => mod.IsWanted && !record.Mods.Contains(mod.Text)))
            yield return new(member, mod.Id, record.Mods.FirstOrDefault(other => PartyRecord.Id(other) == mod.Id) is { } other ? PartyRecord.Version(other) : null);
    }
}
