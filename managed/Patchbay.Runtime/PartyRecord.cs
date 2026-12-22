using System.Globalization;
using System.Security.Cryptography;
using System.Text;
using Patchbay.Internal;

namespace Patchbay.Runtime;

/// <summary>Short texts that Steam friends in the same game can read from each other.</summary>
internal interface IPresence
{
    /// <summary>How many friends may have written something.</summary>
    int FriendCount { get; }

    ulong Friend(int index);

    /// <summary>What a friend wrote, or an empty text.</summary>
    string Read(ulong friend, string key);

    /// <summary>Writes a text of our own. An empty one removes it.</summary>
    void Write(string key, string value);

    /// <summary>Seconds on a clock that is the same for all players, or 0 if there is none.</summary>
    uint Time { get; }
}

/// <summary>
/// The lobby mods a party plays with, and the settings of the host. It never changes: for other mods
/// or other values there is a new one.
/// </summary>
/// <param name="Round">A number of its own.</param>
/// <param name="Start">When it starts to count on Steam's clock, or 0 while the host is asking the others.</param>
/// <param name="Members">Everybody it was made for, see <see cref="PartyRecord.Seat"/>. The host who made it comes first.</param>
/// <param name="Mods">Ids of the mods, each with the values that differ from the default, such as <c>speed=2.0,on=true</c>.</param>
internal sealed record Agreement(string Round, uint Start, IReadOnlyList<string> Members, IReadOnlyDictionary<string, string> Mods)
{
    /// <summary>What a guest repeats to say that he has seen it and can use it.</summary>
    public string Key => $"{Round}.{Start}";

    public bool HasSameMods(IReadOnlyDictionary<string, string> mods) =>
        Mods.Count == mods.Count && Mods.All(mod => mods.TryGetValue(mod.Key, out string? values) && values == mod.Value);
}

/// <summary>What one player tells the others. All of it is untrusted when it comes from somebody else.</summary>
/// <param name="Member">Stands for the player, see <see cref="Tag(ReadOnlySpan{byte})"/>.</param>
/// <param name="Visit">Another one each time the player enters a party, so that old answers are not taken for new ones.</param>
/// <param name="IsPlaying">Whether the player is in a song, played with <paramref name="Now"/>.</param>
/// <param name="Confirmed">From a guest: <see cref="Agreement.Key"/> of the host's <paramref name="Next"/>, or empty.</param>
/// <param name="Mods">The player's lobby mods and what they need, as <c>id@version#build</c>.</param>
/// <param name="Leaving">Mods the player has switched off, but which are still part of <paramref name="Now"/>.</param>
/// <param name="Now">What counts now.</param>
/// <param name="Next">From the host: what is to count next.</param>
internal sealed record PartyRecord(string Member, string Visit, bool IsPlaying, string Confirmed, IReadOnlyList<string> Mods, IReadOnlyList<string> Leaving, Agreement? Now, Agreement? Next)
{
    /// <summary>The text that says who wrote it and names the others by their tags.</summary>
    public const string HeaderKey = "patchbay";

    const string Protocol = "3";
    /// <summary>In front of a mod in the list that is one of <see cref="Leaving"/>. No id starts with it.</summary>
    const char LeavingMark = '-';
    /// <summary>Steam allows 20 texts of 255 bytes. The game itself uses 6.</summary>
    const int KeysPerPart = 4, KeyLength = 240, PartLength = KeysPerPart * KeyLength;
    const string ListKey = HeaderKey, NowKey = HeaderKey + "n", NextKey = HeaderKey + "s";
    const int ModLimit = 64, MemberLimit = 8;
    const int TagLength = 16, RoundLength = 8;

    /// <summary>
    /// A short stand-in for something that must not be published itself, such as an account number.
    /// Only somebody who knows the original can recognise it.
    /// </summary>
    public static string Tag(ReadOnlySpan<byte> content) => Convert.ToHexStringLower(SHA256.HashData(content))[..TagLength];

    static string Tag(string text) => Tag(Encoding.UTF8.GetBytes(text));

    public static string NewRound() => Convert.ToHexStringLower(RandomNumberGenerator.GetBytes(RoundLength / 2));

    /// <summary>A player during one visit to the party.</summary>
    public static string Seat(string member, string visit) => member + visit;

    /// <summary>Eight letters that differ if the text does.</summary>
    public static string Build(string text) => Tag(text)[..RoundLength];

    /// <summary>The first mods of a list, as many as can be sent, even if all of them are leaving.</summary>
    public static T[] Fitting<T>(IEnumerable<T> mods, Func<T, string> text)
    {
        int length = 0;
        return [.. mods.Take(ModLimit).TakeWhile(mod => (length += text(mod).Length + 2) <= PartLength + 1)];
    }

    /// <summary>Whether an agreement is short enough to be sent.</summary>
    public static bool Fits(Agreement agreement) => Text(agreement, _ => 0).Length <= PartLength;

    public void Write(IPresence presence)
    {
        string[] ids = [.. Mods.Concat(Leaving).Select(Id)];
        string list = string.Join(',', Mods.Concat(Leaving.Select(static mod => LeavingMark + mod))), now = Text(Now, id => Array.IndexOf(ids, id)), next = Text(Next, id => Array.IndexOf(ids, id));
        WritePart(presence, ListKey, list);
        WritePart(presence, NowKey, now);
        WritePart(presence, NextKey, next);
        // Last, and with the tags of the others, so that nobody reads it together with old ones.
        presence.Write(HeaderKey, string.Join(';', Protocol, Member, Visit, IsPlaying ? "p" : "m", Confirmed, Tag(list), Tag(now), Tag(next)));
    }

    static void WritePart(IPresence presence, string key, string text)
    {
        for (int i = 0; i < KeysPerPart; i++)
            presence.Write(key + i, i * KeyLength < text.Length ? text.Substring(i * KeyLength, Math.Min(KeyLength, text.Length - i * KeyLength)) : "");
    }

    public static void Remove(IPresence presence)
    {
        presence.Write(HeaderKey, "");
        foreach (string key in (string[])[ListKey, NowKey, NextKey]) WritePart(presence, key, "");
    }

    /// <summary>Who wrote a header, or null if it is empty or from another version of Patchbay.</summary>
    public static string? Writer(string header) => header.Split(';') is [Protocol, var member, ..] && IsHex(member, TagLength) ? member : null;

    /// <summary>Null if the texts are not valid, or do not belong together yet because some are still on their way.</summary>
    public static PartyRecord? Read(IPresence presence, ulong friend, string header)
    {
        if (header.Split(';') is not [Protocol, var member, var visit, ("p" or "m") and var state, var confirmed, var listTag, var nowTag, var nextTag]) return null;
        if (!IsHex(member, TagLength) || !IsHex(visit, RoundLength)) return null;

        string list = ReadPart(presence, friend, ListKey), now = ReadPart(presence, friend, NowKey), next = ReadPart(presence, friend, NextKey);
        if (Tag(list) != listTag || Tag(now) != nowTag || Tag(next) != nextTag) return null;
        string[] entries = list.Length == 0 ? [] : list.Split(','), mods = [.. entries.Select(static entry => entry.StartsWith(LeavingMark) ? entry[1..] : entry)];
        if (mods.Length > ModLimit || !mods.All(IsMod) || mods.Select(Id).Distinct().Count() != mods.Length) return null;
        return TryParse(now, mods, out var current) && TryParse(next, mods, out var suggested)
            ? new PartyRecord(member, visit, state == "p", confirmed, [.. mods.Intersect(entries)], [.. mods.Except(entries)], current, suggested)
            : null;
    }

    static string ReadPart(IPresence presence, ulong friend, string key) =>
        string.Concat(Enumerable.Range(0, KeysPerPart).Select(i => presence.Read(friend, key + i)));

    /// <summary>Two digits per mod for its place in the list, so that the text is as long for every player.</summary>
    static string Text(Agreement? agreement, Func<string, int> place) => agreement is null ? "" : string.Join(';',
        agreement.Round, agreement.Start, string.Join(',', agreement.Members), string.Join('/', agreement.Mods.Select(mod => $"{place(mod.Key):x2}:{mod.Value}")));

    static bool TryParse(string text, string[] mods, out Agreement? agreement)
    {
        agreement = null;
        if (text.Length == 0) return true;
        if (text.Split(';') is not [var round, var start, var members, var used] || !IsHex(round, RoundLength)
            || !uint.TryParse(start, NumberStyles.None, CultureInfo.InvariantCulture, out uint moment)) return false;
        string[] seats = members.Split(',');
        if (seats.Length > MemberLimit || !seats.All(seat => IsHex(seat, TagLength + RoundLength))) return false;
        var values = new Dictionary<string, string>();
        foreach (string mod in used.Length == 0 ? [] : used.Split('/'))
            if (mod.Split(':') is not [{ Length: 2 } place, var settings]
                || !int.TryParse(place, NumberStyles.AllowHexSpecifier, CultureInfo.InvariantCulture, out int index) || index >= mods.Length
                || Values(settings) is null || !values.TryAdd(Id(mods[index]), settings))
                return false;
        agreement = new Agreement(round, moment, seats, values);
        return true;
    }

    /// <summary>The settings in <c>key=value,key=value</c>, or null if it is something else. The values are only known to be harmless letters.</summary>
    public static Dictionary<string, string>? Values(string text)
    {
        var values = new Dictionary<string, string>();
        foreach (string setting in text.Length == 0 ? [] : text.Split(','))
            if (setting.Split('=') is not [var key, { Length: > 0 } value] || !SettingsFile.IsKey(key)
                || !value.All(letter => char.IsAsciiLetterOrDigit(letter) || letter is '.' or '-' or '+') || !values.TryAdd(key, value))
                return null;
        return values;
    }

    /// <summary>The id in <c>id@version#build</c>.</summary>
    public static string Id(string mod) => mod[..mod.IndexOf('@')];

    public static string Version(string mod) => mod[(mod.IndexOf('@') + 1)..mod.IndexOf('#')];

    static bool IsHex(string text, int length) => text.Length == length && text.All(char.IsAsciiHexDigitLower);

    static bool IsMod(string text) =>
        text.Split('@', '#') is [{ Length: > 0 }, { Length: > 0 }, var build] && text.IndexOf('@') < text.IndexOf('#') && IsHex(build, RoundLength)
        && text.All(letter => char.IsAsciiLetterOrDigit(letter) || "@#._-+".Contains(letter));
}