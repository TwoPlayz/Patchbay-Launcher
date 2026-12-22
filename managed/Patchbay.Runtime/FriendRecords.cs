namespace Patchbay.Runtime;

/// <summary>
/// Finds the members of a party among the player's Steam friends, who can be many: only a few of
/// them are looked at per frame, and those who were found are read directly from then on.
/// </summary>
internal sealed class FriendRecords(IPresence presence)
{
    const int FriendsPerFrame = 16;
    /// <summary>Seconds between two searches through all friends.</summary>
    const float Pause = 2;

    readonly Dictionary<ulong, (string Header, PartyRecord? Record)> found = [];
    int position;
    float untilSearch;

    /// <summary>Looks at the next few friends.</summary>
    public void Search(Party party, float seconds)
    {
        if ((untilSearch -= seconds) > 0) return;
        for (int i = 0; i < FriendsPerFrame; i++)
        {
            if (position >= presence.FriendCount)
            {
                (position, untilSearch) = (0, Pause);
                return;
            }
            Look(presence.Friend(position++), party);
        }
    }

    /// <summary>For the start of a song, when nobody notices a longer frame.</summary>
    public void SearchAll(Party party)
    {
        for (int i = 0; i < presence.FriendCount; i++) Look(presence.Friend(i), party);
    }

    void Look(ulong friend, Party party)
    {
        if (!found.ContainsKey(friend) && IsMember(presence.Read(friend, PartyRecord.HeaderKey), party)) found.Add(friend, ("", null));
    }

    static bool IsMember(string header, Party party) => PartyRecord.Writer(header) is { } writer && party.Others.Any(member => member.Tag == writer);

    /// <summary>What the members of the party wrote, by their tags.</summary>
    public Dictionary<string, PartyRecord> Read(Party party)
    {
        var records = new Dictionary<string, PartyRecord>();
        var doubtful = new HashSet<string>();
        foreach (var (friend, (before, last)) in found.ToArray())
        {
            string header = presence.Read(friend, PartyRecord.HeaderKey);
            if (!IsMember(header, party))
            {
                found.Remove(friend);
                continue;
            }
            // He may have written the old texts in another party.
            var record = last?.Member == PartyRecord.Writer(header) ? last : null;
            // While some of the texts are still on their way, what the friend said before counts.
            if (header != before && PartyRecord.Read(presence, friend, header) is { } news) found[friend] = (header, record = news);
            if (record is not null && !records.TryAdd(record.Member, record)) doubtful.Add(record.Member);
        }
        // Two friends claim to be the same player, so one of them is not.
        foreach (string member in doubtful) records.Remove(member);
        return records;
    }
}